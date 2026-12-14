//! Text metrics of the default font (`minecraft:default`): `Font.width(String)` and
//! `Font.plainSubstrByWidth` (`StringSplitter`), for the GUI text fields whose behaviour depends
//! on glyph widths (sign line width, `EditBox` cursor placement and scrolling).
//!
//! The advances come from the real client (`golden/FontDump.java` builds the default `FontSet`
//! from the client jar's providers: space, the bitmap pages, unifont, the missing glyph); they are
//! the same in 26.1.2, 26.2 and 26.3. `tests/golden.rs` checks this module against the real
//! `Font`. Strings are UTF-16 code units, as Java `String` positions are.

use std::sync::OnceLock;

/// `GlyphInfo` per run of codepoints: (first, last, advance, bold offset).
struct Advances(Vec<(u32, u32, f32, f32)>);

fn advances() -> &'static Advances {
    static A: OnceLock<Advances> = OnceLock::new();
    A.get_or_init(|| {
        let mut runs = Vec::new();
        for line in include_str!("../data/font-advances.txt").lines() {
            if line.starts_with('#') || line.is_empty() {
                continue;
            }
            let f: Vec<&str> = line.split(' ').collect();
            let hex = |s: &str| u32::from_str_radix(s, 16).expect("font-advances.txt");
            runs.push((hex(f[0]), hex(f[1]), f[2].parse().expect("advance"), f[3].parse().expect("bold offset")));
        }
        Advances(runs)
    })
}

/// `getGlyph(codepoint).info().getAdvance(bold)` of the default font.
pub fn advance(cp: u32, bold: bool) -> f32 {
    let runs = &advances().0;
    let i = runs.partition_point(|r| r.1 < cp);
    let (adv, off) = runs.get(i).filter(|r| r.0 <= cp).map(|r| (r.2, r.3)).unwrap_or((0.0, 0.0));
    if bold {
        adv + off
    } else {
        adv
    }
}

fn is_high(c: u16) -> bool {
    (0xd800..0xdc00).contains(&c)
}
fn is_low(c: u16) -> bool {
    (0xdc00..0xe000).contains(&c)
}
fn is_surrogate(c: u16) -> bool {
    (0xd800..0xe000).contains(&c)
}
fn to_code_point(high: u16, low: u16) -> u32 {
    ((high as u32 - 0xd800) << 10) + (low as u32 - 0xdc00) + 0x10000
}

/// `StringDecomposer.iterate(string, Style.EMPTY, output)`: (position, codepoint); stops when
/// `output` returns false.
fn iterate(s: &[u16], mut output: impl FnMut(usize, u32) -> bool) -> bool {
    let n = s.len();
    let mut i = 0;
    while i < n {
        let ch = s[i];
        if is_high(ch) {
            if i + 1 >= n {
                if !output(i, 65533) {
                    return false;
                }
                break;
            }
            let low = s[i + 1];
            if is_low(low) {
                if !output(i, to_code_point(ch, low)) {
                    return false;
                }
                i += 1;
            } else if !output(i, 65533) {
                return false;
            }
        } else if !output(i, if is_surrogate(ch) { 65533 } else { ch as u32 }) {
            return false;
        }
        i += 1;
    }
    true
}

/// `StringDecomposer.iterateBackwards(string, Style.EMPTY, output)`
fn iterate_backwards(s: &[u16], mut output: impl FnMut(usize, u32) -> bool) -> bool {
    let mut i = s.len() as isize - 1;
    while i >= 0 {
        let ch = s[i as usize];
        if is_low(ch) {
            if i - 1 < 0 {
                if !output(0, 65533) {
                    return false;
                }
                break;
            }
            let high = s[i as usize - 1];
            if is_high(high) {
                i -= 1;
                if !output(i as usize, to_code_point(high, ch)) {
                    return false;
                }
            } else if !output(i as usize, 65533) {
                return false;
            }
        } else if !output(i as usize, if is_surrogate(ch) { 65533 } else { ch as u32 }) {
            return false;
        }
        i -= 1;
    }
    true
}

/// `StringDecomposer.iterateFormatted(string, Style.EMPTY, output)` with the only part of the
/// style that changes widths: bold (`§l` sets it, a colour code clears it, `§r` resets).
fn iterate_formatted(s: &[u16], output: impl FnMut(usize, bool, u32) -> bool) -> bool {
    iterate_formatted_from(s, 0, false, output)
}

/// `iterateFormatted(string, offset, currentStyle, resetStyle = Style.EMPTY, output)`, the style
/// reduced to bold.
fn iterate_formatted_from(s: &[u16], offset: usize, bold: bool, mut output: impl FnMut(usize, bool, u32) -> bool) -> bool {
    let n = s.len();
    let mut bold = bold;
    let mut i = offset;
    while i < n {
        let ch = s[i];
        if ch == 167 {
            if i + 1 >= n {
                break;
            }
            // ChatFormatting.getByCode(Character.toLowerCase(code))
            let code = char::from_u32(s[i + 1] as u32).map(|c| c.to_lowercase().next().unwrap_or(c)).unwrap_or('\0');
            match code {
                '0'..='9' | 'a'..='f' => bold = false,
                'l' => bold = true,
                'r' => bold = false,
                'k' | 'm' | 'n' | 'o' => {}
                _ => {}
            }
            i += 2;
            continue;
        }
        if is_high(ch) {
            if i + 1 >= n {
                if !output(i, bold, 65533) {
                    return false;
                }
                break;
            }
            let low = s[i + 1];
            if is_low(low) {
                if !output(i, bold, to_code_point(ch, low)) {
                    return false;
                }
                i += 1;
            } else if !output(i, bold, 65533) {
                return false;
            }
        } else if !output(i, bold, if is_surrogate(ch) { 65533 } else { ch as u32 }) {
            return false;
        }
        i += 1;
    }
    true
}

/// `StringSplitter.stringWidth(String)`
pub fn string_width(s: &[u16]) -> f32 {
    let mut result = 0.0f32;
    iterate_formatted(s, |_, bold, cp| {
        result += advance(cp, bold);
        true
    });
    result
}

/// `Mth.ceil(float)`
fn ceil(f: f32) -> i32 {
    let i = f as i32;
    if f > i as f32 {
        i + 1
    } else {
        i
    }
}

/// `Font.width(String)`
pub fn width(s: &[u16]) -> i32 {
    ceil(string_width(s))
}

/// `Font.width(String)` of a Rust string.
pub fn width_str(s: &str) -> i32 {
    width(&s.encode_utf16().collect::<Vec<u16>>())
}

/// `StringSplitter.plainIndexAtWidth(str, maxWidth, Style.EMPTY)`: the length of
/// `plainSubstrByWidth(str, maxWidth)`.
pub fn plain_index_at_width(s: &[u16], max_width: i32) -> usize {
    let mut max = max_width as f32;
    let mut position = 0;
    iterate(s, |pos, cp| {
        max -= advance(cp, false);
        if max >= 0.0 {
            position = pos + if cp >= 0x10000 { 2 } else { 1 };
            true
        } else {
            false
        }
    });
    position
}

/// `Font.plainSubstrByWidth(str, width)`
pub fn plain_head_by_width(s: &[u16], max_width: i32) -> &[u16] {
    &s[..plain_index_at_width(s, max_width)]
}

/// `Font.plainSubstrByWidth(str, width, true)` (`plainTailByWidth`): the start of the tail.
pub fn plain_tail_start(s: &[u16], max_width: i32) -> usize {
    let mut current = 0.0f32;
    let mut result = s.len();
    iterate_backwards(s, |pos, cp| {
        current += advance(cp, false);
        if current > max_width as f32 {
            return false;
        }
        result = pos;
        true
    });
    result
}

/// `Font.plainSubstrByWidth(str, width, true)`
pub fn plain_tail_by_width(s: &[u16], max_width: i32) -> &[u16] {
    &s[plain_tail_start(s, max_width)..]
}

/// `StringSplitter.splitLines(input, maxWidth, Style.EMPTY, false, output)`: the (start, end) of
/// every line (`LineBreakFinder`: break at the last space before the width is exceeded, else at
/// the character that exceeds it, or at a line feed; a space or line feed at the break is dropped).
pub fn split_lines(s: &[u16], max_width: i32) -> Vec<(usize, usize)> {
    let mut lines = Vec::new();
    let size = s.len();
    let mut start = 0;
    let mut bold = false;
    let max = (max_width as f32).max(1.0);
    while start < size {
        // LineBreakFinder
        let mut line_break: Option<(usize, bool)> = None;
        let mut had_non_zero = false;
        let mut width = 0.0f32;
        let mut last_space: Option<(usize, bool)> = None;
        let mut next_char = 0usize;
        let end_of_text = iterate_formatted_from(s, start, bold, |pos, b, cp| {
            if cp == 10 {
                line_break = Some((pos, b));
                return false;
            }
            if cp == 32 {
                last_space = Some((pos, b));
            }
            let w = advance(cp, b);
            width += w;
            if !had_non_zero || width <= max {
                had_non_zero |= w != 0.0;
                next_char = pos + if cp >= 0x10000 { 2 } else { 1 };
                true
            } else {
                line_break = Some(last_space.unwrap_or((pos, b)));
                false
            }
        });
        if end_of_text {
            lines.push((start, size));
            break;
        }
        let (brk, style) = match line_break {
            Some(x) => x,
            None => (next_char, false),
        };
        let first_tail = s[brk];
        let adjusted = if first_tail != b'\n' as u16 && first_tail != b' ' as u16 { brk } else { brk + 1 };
        lines.push((start, brk));
        start = adjusted;
        bold = style;
    }
    lines
}

/// `StringUtil.endsWithNewLine(s)` (`(?:\r\n|\v)$`): the last char is vertical whitespace.
pub fn ends_with_new_line(s: &[u16]) -> bool {
    matches!(s.last(), Some(&c) if matches!(c, 0x0a | 0x0b | 0x0c | 0x0d | 0x85 | 0x2028 | 0x2029))
}
