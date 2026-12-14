//! `Tag.toString()` (`StringTagVisitor`): the flattened SNBT the game writes when a Codec stores
//! NBT as a string (`TagParser.FLATTENED_CODEC`, used by NBT predicates).

use crate::hash::unwrap_list_element;
use golem::nbt::Tag;
use std::fmt::Write;

/// `Float.toString` / `Double.toString` layout applied to shortest round-trip digits.
fn java_fp(sci: String, out: &mut String) {
    // `sci` is Rust's `{:e}`: [-]d[.ddd]e[-]x with the shortest digits that round-trip.
    let (mant, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let (neg, mant) = match mant.strip_prefix('-') {
        Some(m) => (true, m),
        None => (false, mant),
    };
    let digits: String = mant.chars().filter(|c| *c != '.').collect();
    if neg {
        out.push('-');
    }
    if (-3..7).contains(&exp) {
        if exp >= 0 {
            let int_len = exp as usize + 1;
            if digits.len() <= int_len {
                out.push_str(&digits);
                out.extend(std::iter::repeat('0').take(int_len - digits.len()));
                out.push_str(".0");
            } else {
                out.push_str(&digits[..int_len]);
                out.push('.');
                out.push_str(&digits[int_len..]);
            }
        } else {
            out.push_str("0.");
            out.extend(std::iter::repeat('0').take((-exp - 1) as usize));
            out.push_str(&digits);
        }
    } else {
        out.push_str(&digits[..1]);
        out.push('.');
        if digits.len() > 1 {
            out.push_str(&digits[1..]);
        } else {
            out.push('0');
        }
        let _ = write!(out, "E{exp}");
    }
}

pub fn java_float(v: f32, out: &mut String) {
    if v.is_nan() {
        out.push_str("NaN");
    } else if v.is_infinite() {
        out.push_str(if v > 0.0 { "Infinity" } else { "-Infinity" });
    } else if v == 0.0 {
        out.push_str(if v.is_sign_negative() { "-0.0" } else { "0.0" });
    } else {
        java_fp(format!("{v:e}"), out);
    }
}

pub fn java_double(v: f64, out: &mut String) {
    if v.is_nan() {
        out.push_str("NaN");
    } else if v.is_infinite() {
        out.push_str(if v > 0.0 { "Infinity" } else { "-Infinity" });
    } else if v == 0.0 {
        out.push_str(if v.is_sign_negative() { "-0.0" } else { "0.0" });
    } else {
        java_fp(format!("{v:e}"), out);
    }
}

/// `StringTag.quoteAndEscape`
pub fn quote(s: &str, out: &mut String) {
    let mut q = None;
    let mut body = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => body.push_str("\\\\"),
            '"' | '\'' => {
                let quote = *q.get_or_insert(if c == '"' { '\'' } else { '"' });
                if quote == c {
                    body.push('\\');
                }
                body.push(c);
            }
            '\u{8}' => body.push_str("\\b"),
            '\t' => body.push_str("\\t"),
            '\n' => body.push_str("\\n"),
            '\u{c}' => body.push_str("\\f"),
            '\r' => body.push_str("\\r"),
            c if c < ' ' => {
                let _ = write!(body, "\\x{:02x}", c as u32);
            }
            c => body.push(c),
        }
    }
    let quote = q.unwrap_or('"');
    out.push(quote);
    out.push_str(&body);
    out.push(quote);
}

fn key(s: &str, out: &mut String) {
    let b = s.as_bytes();
    let start_ok = b.first().is_some_and(|c| c.is_ascii_alphabetic() || *c == b'.' || *c == b'_');
    let rest_ok = b.iter().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'+' | b'-'));
    if start_ok && rest_ok && !s.eq_ignore_ascii_case("true") && !s.eq_ignore_ascii_case("false") {
        out.push_str(s);
    } else {
        quote(s, out);
    }
}

fn write_tag(t: &Tag, out: &mut String) {
    match t {
        Tag::End => out.push_str("END"),
        Tag::Byte(v) => {
            let _ = write!(out, "{v}b");
        }
        Tag::Short(v) => {
            let _ = write!(out, "{v}s");
        }
        Tag::Int(v) => {
            let _ = write!(out, "{v}");
        }
        Tag::Long(v) => {
            let _ = write!(out, "{v}L");
        }
        Tag::Float(v) => {
            java_float(*v, out);
            out.push('f');
        }
        Tag::Double(v) => {
            java_double(*v, out);
            out.push('d');
        }
        Tag::String(s) => quote(s, out),
        Tag::ByteArray(a) => {
            out.push_str("[B;");
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                let _ = write!(out, "{x}B");
            }
            out.push(']');
        }
        Tag::IntArray(a) => {
            out.push_str("[I;");
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                let _ = write!(out, "{x}");
            }
            out.push(']');
        }
        Tag::LongArray(a) => {
            out.push_str("[L;");
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                let _ = write!(out, "{x}L");
            }
            out.push(']');
        }
        Tag::List(l) => {
            out.push('[');
            for (i, x) in l.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_tag(unwrap_list_element(x), out);
            }
            out.push(']');
        }
        Tag::Compound(m) => {
            // Entry.comparingByKey(): String.compareTo, i.e. UTF-16 code unit order.
            let mut idx: Vec<usize> = (0..m.len()).collect();
            idx.sort_by(|a, b| m[*a].0.encode_utf16().cmp(m[*b].0.encode_utf16()));
            out.push('{');
            for (n, i) in idx.into_iter().enumerate() {
                if n > 0 {
                    out.push(',');
                }
                key(&m[i].0, out);
                out.push(':');
                write_tag(&m[i].1, out);
            }
            out.push('}');
        }
    }
}

pub fn to_snbt(t: &Tag) -> String {
    let mut s = String::new();
    write_tag(t, &mut s);
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn floats() {
        let f = |v: f32| {
            let mut s = String::new();
            java_float(v, &mut s);
            s
        };
        let d = |v: f64| {
            let mut s = String::new();
            java_double(v, &mut s);
            s
        };
        assert_eq!(f(1.0), "1.0");
        assert_eq!(f(0.1), "0.1");
        assert_eq!(f(1.5e10), "1.5E10");
        assert_eq!(f(1.0e7), "1.0E7");
        assert_eq!(f(9999999.0), "9999999.0");
        assert_eq!(f(0.001), "0.001");
        assert_eq!(f(0.0001), "1.0E-4");
        assert_eq!(d(123456.789), "123456.789");
        assert_eq!(d(-2.5e-7), "-2.5E-7");
        assert_eq!(d(100.0), "100.0");
    }
}
