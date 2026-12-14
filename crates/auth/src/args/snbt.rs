//! `SnbtGrammar` (the 26.x packrat SNBT parser behind `TagParser`), reduced to "does it parse,
//! where does it end, and what kind of tag is it".
//!
//! The grammar's terminals skip whitespace *before* matching (`StringReaderTerms.character`,
//! `NumberRunParseRule`, `UnquotedStringParseRule`), never after, so a parsed value ends right
//! behind its last character. That is mirrored here terminal by terminal.
//!
//! Not ported: `\N{unicode name}` escapes are accepted for any well-formed name (vanilla looks the
//! name up in the JDK's Unicode table), and the arguments of `bool(…)` / `uuid(…)` are not
//! type-checked.

use crate::command::{StringReader, SyntaxError};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Compound,
    List,
    String,
    Number,
    Other,
}

type R<T> = Result<T, SyntaxError>;

fn is(c: u16, ch: char) -> bool {
    c == ch as u16
}

/// `StringReaderTerms.character(c)`.
fn character(r: &mut StringReader<'_>, ch: char) -> bool {
    one_of(r, &[ch]).is_some()
}

/// `StringReaderTerms.characters(a, b)`: skip whitespace, then read one of the characters.
fn one_of(r: &mut StringReader<'_>, chars: &[char]) -> Option<char> {
    let save = r.cursor();
    r.skip_whitespace();
    if r.can_read() {
        let c = r.read();
        if let Some(ch) = chars.iter().find(|ch| is(c, **ch)) {
            return Some(*ch);
        }
    }
    r.set_cursor(save);
    None
}

/// `positiveLookahead(character(…))`.
fn lookahead(r: &StringReader<'_>, pred: impl Fn(u16) -> bool) -> bool {
    let mut p = r.clone();
    p.skip_whitespace();
    p.can_read() && pred(p.peek())
}

fn can_start_number(c: u16) -> bool {
    matches!(char::from_u32(c as u32), Some('+' | '-' | '.' | '0'..='9'))
}

/// `NumberRunParseRule`: a run of accepted characters that neither starts nor ends with `_`.
fn numeral(r: &mut StringReader<'_>, accepted: impl Fn(char) -> bool) -> Option<String> {
    let save = r.cursor();
    r.skip_whitespace();
    let start = r.cursor();
    while r.can_read() && char::from_u32(r.peek() as u32).is_some_and(|c| accepted(c) || c == '_') {
        r.skip();
    }
    let t = r.text(start, r.cursor());
    if t.is_empty() || t.starts_with('_') || t.ends_with('_') {
        r.set_cursor(save);
        return None;
    }
    Some(t)
}
fn decimal(r: &mut StringReader<'_>) -> Option<String> {
    numeral(r, |c| c.is_ascii_digit())
}

/// `sign`.
fn sign(r: &mut StringReader<'_>) -> Option<bool> {
    one_of(r, &['+', '-']).map(|c| c == '-')
}

/// `float_exponent_part`.
fn exponent(r: &mut StringReader<'_>) -> Option<String> {
    let save = r.cursor();
    one_of(r, &['e', 'E'])?;
    let neg = sign(r).unwrap_or(false);
    match decimal(r) {
        Some(d) => Some(format!("{}{}", if neg { "-" } else { "" }, d.replace('_', ""))),
        None => {
            r.set_cursor(save);
            None
        }
    }
}

/// `float_type_suffix`: Some(true) = float.
fn float_suffix(r: &mut StringReader<'_>) -> Option<bool> {
    one_of(r, &['f', 'F', 'd', 'D']).map(|c| c == 'f' || c == 'F')
}

/// `float_literal`. `Err` is a failure behind a cut (no other alternative of the literal applies).
fn float_literal(r: &mut StringReader<'_>) -> Option<bool> {
    let save = r.cursor();
    let neg = sign(r).unwrap_or(false);
    let after_sign = r.cursor();
    // (whole, fraction, exponent, is_float)
    let mut parts: Option<(String, String, Option<String>, bool)> = None;
    // whole '.' cut [fraction] [exponent] [suffix]
    if let Some(whole) = decimal(r) {
        if character(r, '.') {
            let frac = decimal(r).unwrap_or_default();
            let exp = exponent(r);
            let f = float_suffix(r).unwrap_or(false);
            parts = Some((whole, frac, exp, f));
        } else {
            r.set_cursor(after_sign);
        }
    }
    // '.' cut fraction [exponent] [suffix]
    if parts.is_none() && character(r, '.') {
        match decimal(r) {
            Some(frac) => {
                let exp = exponent(r);
                let f = float_suffix(r).unwrap_or(false);
                parts = Some((String::new(), frac, exp, f));
            }
            None => {
                r.set_cursor(save);
                return None;
            }
        }
    }
    // whole exponent cut [suffix]  |  whole [exponent] suffix
    if parts.is_none() {
        if let Some(whole) = decimal(r) {
            if let Some(exp) = exponent(r) {
                let f = float_suffix(r).unwrap_or(false);
                parts = Some((whole, String::new(), Some(exp), f));
            } else if let Some(f) = float_suffix(r) {
                parts = Some((whole, String::new(), None, f));
            }
        }
    }
    let Some((whole, frac, exp, is_float)) = parts else {
        r.set_cursor(save);
        return None;
    };
    // createFloat: the value must be finite in its type (default double).
    let text = format!("{}{}.{}e{}", if neg { "-" } else { "" }, if whole.is_empty() { "0".into() } else { whole.replace('_', "") }, if frac.is_empty() { "0".into() } else { frac.replace('_', "") }, exp.unwrap_or_else(|| "0".into()));
    let finite = if is_float { text.parse::<f32>().is_ok_and(|v| v.is_finite()) } else { text.parse::<f64>().is_ok_and(|v| v.is_finite()) };
    if !finite {
        r.set_cursor(save);
        return None;
    }
    Some(true)
}

#[derive(Clone, Copy, PartialEq)]
enum IntType {
    Byte,
    Short,
    Int,
    Long,
}

/// `integer_suffix`: (signedness if given, type).
fn integer_suffix(r: &mut StringReader<'_>) -> Option<(Option<bool>, IntType)> {
    let save = r.cursor();
    let ty = |c: char| match c.to_ascii_lowercase() {
        'b' => IntType::Byte,
        's' => IntType::Short,
        'i' => IntType::Int,
        _ => IntType::Long,
    };
    // (u|U) (b|s|i|l)
    if one_of(r, &['u', 'U']).is_some() {
        if let Some(c) = one_of(r, &['b', 'B', 's', 'S', 'i', 'I', 'l', 'L']) {
            return Some((Some(false), ty(c)));
        }
        r.set_cursor(save);
    }
    // (s|S) (b|s|i|l)
    if one_of(r, &['s', 'S']).is_some() {
        if let Some(c) = one_of(r, &['b', 'B', 's', 'S', 'i', 'I', 'l', 'L']) {
            return Some((Some(true), ty(c)));
        }
        r.set_cursor(save);
    }
    one_of(r, &['b', 'B', 's', 'S', 'i', 'I', 'l', 'L']).map(|c| (None, ty(c)))
}

/// `integer_literal` followed by `IntegerLiteral.create`. `array` = the element type forced by an
/// array prefix (`create(ops, type, state)` is then called with the suffix's type or the array's).
fn integer_literal(r: &mut StringReader<'_>) -> Option<()> {
    let save = r.cursor();
    let fail = |r: &mut StringReader<'_>| {
        r.set_cursor(save);
        None
    };
    let neg = sign(r).unwrap_or(false);
    let (radix, digits) = if character(r, '0') {
        // cut: nothing outside this branch may match any more
        if one_of(r, &['x', 'X']).is_some() {
            match numeral(r, |c| c.is_ascii_hexdigit()) {
                Some(d) => (16, d),
                None => return fail(r),
            }
        } else {
            let after_zero = r.cursor();
            let bin = if one_of(r, &['b', 'B']).is_some() { numeral(r, |c| c == '0' || c == '1') } else { None };
            match bin {
                Some(d) => (2, d),
                None => {
                    r.set_cursor(after_zero);
                    if decimal(r).is_some() {
                        return fail(r); // ERROR_LEADING_ZERO_NOT_ALLOWED
                    }
                    (10, "0".to_owned())
                }
            }
        }
    } else {
        match decimal(r) {
            Some(d) => (10, d),
            None => return fail(r),
        }
    };
    let (signed, ty) = integer_suffix(r).map(|(s, t)| (s, Some(t))).unwrap_or((None, None));
    let ty = ty.unwrap_or(IntType::Int);
    let signed = signed.unwrap_or(radix == 10);
    if !signed && neg {
        return fail(r); // ERROR_EXPECTED_NON_NEGATIVE_NUMBER
    }
    let clean = digits.replace('_', "");
    let Ok(magnitude) = u128::from_str_radix(&clean, radix) else { return fail(r) };
    let bits = match ty {
        IntType::Byte => 8,
        IntType::Short => 16,
        IntType::Int => 32,
        IntType::Long => 64,
    };
    let ok = if signed {
        let limit = 1u128 << (bits - 1);
        if neg {
            magnitude <= limit
        } else {
            magnitude < limit
        }
    } else {
        magnitude < (1u128 << bits)
    };
    if !ok {
        return fail(r);
    }
    Some(())
}

/// `string_escape_sequence` (after the backslash).
fn escape(r: &mut StringReader<'_>) -> bool {
    let Some(c) = one_of(r, &['b', 's', 't', 'n', 'f', 'r', '\\', '\'', '"', 'x', 'u', 'U', 'N']) else { return false };
    let hex = |r: &mut StringReader<'_>, n: usize| -> Option<u32> {
        if !r.can_read_n(n) {
            return None;
        }
        let t = r.text(r.cursor(), r.cursor() + n);
        if !t.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        r.set_cursor(r.cursor() + n);
        u32::from_str_radix(&t, 16).ok()
    };
    match c {
        'x' => hex(r, 2).is_some(),
        'u' => hex(r, 4).is_some(),
        // Character.isValidCodePoint
        'U' => hex(r, 8).is_some_and(|cp| cp <= 0x10ffff),
        'N' => {
            if !character(r, '{') {
                return false;
            }
            // UNICODE_NAME = [-a-zA-Z0-9 ]+
            let start = r.cursor();
            while r.can_read() && char::from_u32(r.peek() as u32).is_some_and(|c| c.is_ascii_alphanumeric() || c == '-' || c == ' ') {
                r.skip();
            }
            r.cursor() > start && character(r, '}')
        }
        _ => true,
    }
}

/// `quoted_string_literal`; the reader is before the opening quote (whitespace allowed).
fn quoted(r: &mut StringReader<'_>) -> Option<Vec<u16>> {
    let save = r.cursor();
    let q = one_of(r, &['"', '\''])?;
    let other = if q == '"' { '\'' } else { '"' };
    let mut out = Vec::new();
    loop {
        // plain chunk: 1+ characters that are not quotes or backslashes
        let start = r.cursor();
        while r.can_read() && !is(r.peek(), '"') && !is(r.peek(), '\'') && !is(r.peek(), '\\') {
            r.skip();
        }
        if r.cursor() > start {
            out.extend_from_slice(r.slice(start, r.cursor()));
            continue;
        }
        let before = r.cursor();
        if character(r, '\\') {
            if escape(r) {
                out.push('?' as u16);
                continue;
            }
            r.set_cursor(before);
            break;
        }
        if character(r, other) {
            out.push(other as u16);
            continue;
        }
        break;
    }
    if character(r, q) {
        Some(out)
    } else {
        r.set_cursor(save);
        None
    }
}

/// `UnquotedStringParseRule(1, …)`.
fn unquoted(r: &mut StringReader<'_>) -> Option<Vec<u16>> {
    let save = r.cursor();
    r.skip_whitespace();
    let v = r.read_unquoted_string();
    if v.is_empty() {
        r.set_cursor(save);
        None
    } else {
        Some(v.to_vec())
    }
}

/// `Term.repeatedWithTrailingSeparator(element, …, character(','))`.
fn repeated(r: &mut StringReader<'_>, mut element: impl FnMut(&mut StringReader<'_>) -> bool) {
    let mut first = true;
    loop {
        let before_sep = r.cursor();
        if !first && !character(r, ',') {
            r.set_cursor(before_sep);
            break;
        }
        let after_sep = r.cursor();
        if !element(r) {
            r.set_cursor(after_sep);
            break;
        }
        first = false;
    }
}

/// `literal`.
fn literal(r: &mut StringReader<'_>, depth: usize) -> Option<Kind> {
    if depth > 512 {
        return None;
    }
    let save = r.cursor();
    if lookahead(r, can_start_number) {
        if float_literal(r).is_some() || integer_literal(r).is_some() {
            return Some(Kind::Number);
        }
        // Falls through to `unquoted_string_or_builtin`, which rejects a number-like start.
        r.set_cursor(save);
        return None;
    }
    if lookahead(r, |c| is(c, '"') || is(c, '\'')) {
        return quoted(r).map(|_| Kind::String);
    }
    if lookahead(r, |c| is(c, '{')) {
        // map_literal
        character(r, '{');
        let mut bad = false;
        repeated(r, |r| {
            let before = r.cursor();
            let key = if lookahead(r, |c| is(c, '"') || is(c, '\'')) { quoted(r) } else { unquoted(r) };
            let ok = match key {
                Some(k) => character(r, ':') && literal(r, depth + 1).is_some() && !k.is_empty(),
                None => false,
            };
            if !ok {
                r.set_cursor(before);
            }
            let _ = &mut bad;
            ok
        });
        if character(r, '}') {
            return Some(Kind::Compound);
        }
        r.set_cursor(save);
        return None;
    }
    if lookahead(r, |c| is(c, '[')) {
        character(r, '[');
        let after_open = r.cursor();
        let mut array = false;
        if one_of(r, &['B', 'L', 'I']).is_some() && character(r, ';') {
            array = true;
            repeated(r, |r| integer_literal(r).is_some());
            if !character(r, ']') {
                // No cut in this alternative: retry as a plain list.
                array = false;
            }
        }
        if array {
            return Some(Kind::Other);
        }
        r.set_cursor(after_open);
        repeated(r, |r| literal(r, depth + 1).is_some());
        if character(r, ']') {
            return Some(Kind::List);
        }
        r.set_cursor(save);
        return None;
    }
    // unquoted_string_or_builtin
    let Some(name) = unquoted(r) else {
        r.set_cursor(save);
        return None;
    };
    let after_name = r.cursor();
    if character(r, '(') {
        let mut count = 0;
        repeated(r, |r| {
            let ok = literal(r, depth + 1).is_some();
            if ok {
                count += 1;
            }
            ok
        });
        if character(r, ')') {
            // SnbtOperations.BUILTIN_OPERATIONS: bool(x), uuid(x)
            let n = String::from_utf16_lossy(&name);
            if (n == "bool" || n == "uuid") && count == 1 {
                return Some(Kind::Other);
            }
            r.set_cursor(save);
            return None;
        }
        r.set_cursor(after_name);
    }
    Some(Kind::String)
}

/// `TagParser.parseAsArgument(reader)` (`Grammar.parseForCommands`): one SNBT value from the
/// reader's cursor.
pub fn parse(r: &mut StringReader<'_>) -> R<Kind> {
    let start = r.cursor();
    match literal(r, 0) {
        Some(k) => Ok(k),
        None => {
            r.set_cursor(start);
            Err(SyntaxError)
        }
    }
}

/// `TagParser.parseCompoundAsArgument(reader)`.
pub fn parse_compound(r: &mut StringReader<'_>) -> R<()> {
    if parse(r)? == Kind::Compound {
        Ok(())
    } else {
        Err(SyntaxError)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Option<(Kind, usize)> {
        let u: Vec<u16> = s.encode_utf16().collect();
        let mut r = StringReader::new(&u);
        parse(&mut r).ok().map(|k| (k, r.cursor()))
    }

    #[test]
    fn spans() {
        assert_eq!(p("{a:1b, b:[1,2,3], c:\"x y\"} rest"), Some((Kind::Compound, 26)));
        assert_eq!(p("{}"), Some((Kind::Compound, 2)));
        assert_eq!(p("{a:1,}"), Some((Kind::Compound, 6)));
        assert_eq!(p("[I;1,2,3]"), Some((Kind::Other, 9)));
        assert_eq!(p("[Bob, Ian]"), Some((Kind::List, 10)));
        assert_eq!(p("1.5f x"), Some((Kind::Number, 4)));
        assert_eq!(p("0x7f"), Some((Kind::Number, 4)));
        assert_eq!(p("0b"), Some((Kind::Number, 2)));
        assert_eq!(p("012"), None);
        assert_eq!(p("300b"), None);
        assert_eq!(p("hello world"), Some((Kind::String, 5)));
        assert_eq!(p("bool(1)"), Some((Kind::Other, 7)));
        assert_eq!(p("'it\\'s'"), Some((Kind::String, 7)));
        assert_eq!(p("{a:}"), None);
        assert_eq!(p("{\"\":1}"), None);
        assert_eq!(p("-"), None);
    }
}
