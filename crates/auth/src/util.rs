//! Small self-contained helpers: Java-compatible instants, base64, hex, UUID text forms, Gson string escaping.

use std::fmt;

/// A `java.time.Instant`: seconds since the epoch plus nanoseconds (0..1e9).
///
/// Vanilla keeps full `Instant` precision in memory but the wire carries epoch **milliseconds**
/// (`FriendlyByteBuf.writeInstant` = `writeLong(toEpochMilli())`) and chat signatures hash epoch
/// **seconds** (`SignedMessageBody.updateSignature`). Both conversions floor.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Instant {
    pub secs: i64,
    pub nanos: u32,
}

impl Instant {
    pub const EPOCH: Instant = Instant { secs: 0, nanos: 0 };

    /// `Instant.ofEpochMilli`.
    pub fn from_millis(ms: i64) -> Instant {
        Instant { secs: ms.div_euclid(1000), nanos: (ms.rem_euclid(1000) as u32) * 1_000_000 }
    }
    /// `Instant.toEpochMilli` (floors; saturates instead of throwing `ArithmeticException`).
    pub fn to_millis(self) -> i64 {
        self.secs.saturating_mul(1000).saturating_add((self.nanos / 1_000_000) as i64)
    }
    /// `Instant.getEpochSecond`.
    pub fn epoch_second(self) -> i64 {
        self.secs
    }
    /// `Instant.now()` (microsecond resolution, like the JVM on Linux).
    pub fn now() -> Instant {
        match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
            Ok(d) => Instant { secs: d.as_secs() as i64, nanos: d.subsec_micros() * 1000 },
            Err(e) => {
                let d = e.duration();
                let mut secs = -(d.as_secs() as i64);
                let mut nanos = d.subsec_micros() * 1000;
                if nanos > 0 {
                    secs -= 1;
                    nanos = 1_000_000_000 - nanos;
                }
                Instant { secs, nanos }
            }
        }
    }
    pub fn plus_secs(self, s: i64) -> Instant {
        Instant { secs: self.secs.saturating_add(s), nanos: self.nanos }
    }
    pub fn is_before(self, o: Instant) -> bool {
        self < o
    }
    pub fn is_after(self, o: Instant) -> bool {
        self > o
    }

    /// `Instant.parse` for the forms the services emit: `YYYY-MM-DDTHH:MM[:SS[.fraction]]` followed
    /// by `Z` or a `±HH[:MM[:SS]]` offset. Fractions are truncated to nanoseconds (Java rejects more
    /// than 9 digits; so do we).
    pub fn parse(s: &str) -> Option<Instant> {
        let b = s.as_bytes();
        let mut i = 0;
        let neg = match b.first()? {
            b'-' => {
                i = 1;
                true
            }
            b'+' => {
                i = 1;
                false
            }
            _ => false,
        };
        let ystart = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i - ystart < 4 || i - ystart > 10 {
            return None;
        }
        let mut year: i64 = s[ystart..i].parse().ok()?;
        if neg {
            year = -year;
        }
        let num2 = |i: &mut usize| -> Option<i64> {
            if *i + 2 > b.len() || !b[*i].is_ascii_digit() || !b[*i + 1].is_ascii_digit() {
                return None;
            }
            let v = ((b[*i] - b'0') * 10 + (b[*i + 1] - b'0')) as i64;
            *i += 2;
            Some(v)
        };
        let expect = |i: &mut usize, c: u8| -> Option<()> {
            if *i < b.len() && b[*i].to_ascii_uppercase() == c {
                *i += 1;
                Some(())
            } else {
                None
            }
        };
        expect(&mut i, b'-')?;
        let month = num2(&mut i)?;
        expect(&mut i, b'-')?;
        let day = num2(&mut i)?;
        expect(&mut i, b'T')?;
        let hour = num2(&mut i)?;
        expect(&mut i, b':')?;
        let min = num2(&mut i)?;
        let mut sec = 0;
        let mut nanos: u32 = 0;
        if i < b.len() && b[i] == b':' {
            i += 1;
            sec = num2(&mut i)?;
            if i < b.len() && b[i] == b'.' {
                i += 1;
                let fs = i;
                while i < b.len() && b[i].is_ascii_digit() {
                    i += 1;
                }
                let digits = i - fs;
                if digits > 9 {
                    return None;
                }
                if digits > 0 {
                    let v: u32 = s[fs..i].parse().ok()?;
                    nanos = v * 10u32.pow(9 - digits as u32);
                }
            }
        }
        if !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month) || hour > 24 || min > 59 || sec > 60 {
            return None;
        }
        let mut offset = 0i64;
        match b.get(i)?.to_ascii_uppercase() {
            b'Z' => i += 1,
            sign @ (b'+' | b'-') => {
                i += 1;
                let h = num2(&mut i)?;
                let mut m = 0;
                let mut sc = 0;
                if i < b.len() && b[i] == b':' {
                    i += 1;
                    m = num2(&mut i)?;
                    if i < b.len() && b[i] == b':' {
                        i += 1;
                        sc = num2(&mut i)?;
                    }
                }
                offset = h * 3600 + m * 60 + sc;
                if sign == b'-' {
                    offset = -offset;
                }
            }
            _ => return None,
        }
        if i != b.len() {
            return None;
        }
        if hour == 24 && (min != 0 || sec != 0 || nanos != 0) {
            return None;
        }
        // A leap second (":60") is smeared onto the last second by java.time's lenient instant parser.
        let sec = sec.min(59);
        let days = days_from_civil(year, month, day);
        Some(Instant { secs: days * 86400 + hour * 3600 + min * 60 + sec - offset, nanos })
    }
}

fn is_leap(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}
fn days_in_month(y: i64, m: i64) -> i64 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            if is_leap(y) {
                29
            } else {
                28
            }
        }
    }
}
/// Days since 1970-01-01 for a proleptic Gregorian date (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// A string that must never be printed: access tokens, refresh tokens, device codes.
/// `Debug`/`Display` render a fixed placeholder; use [`Secret::expose`] at the point of use.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(s: impl Into<String>) -> Secret {
        Secret(s.into())
    }
    pub fn expose(&self) -> &str {
        &self.0
    }
}
impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[redacted]")
    }
}
impl fmt::Display for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[redacted]")
    }
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// `Base64.getEncoder().encodeToString`.
pub fn b64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        out.push(B64[(n >> 18) as usize & 63] as char);
        out.push(B64[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { B64[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { B64[n as usize & 63] as char } else { '=' });
    }
    out
}

fn b64_val(c: u8) -> Option<u32> {
    Some(match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => return None,
    } as u32)
}

fn b64_decode_inner(s: &str, mime: bool) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let mut acc = 0u32;
    let mut n = 0;
    let mut pad = 0;
    for &c in s.as_bytes() {
        if c == b'=' {
            pad += 1;
            continue;
        }
        match b64_val(c) {
            Some(v) => {
                if pad > 0 {
                    return None; // data after padding
                }
                acc = acc << 6 | v;
                n += 1;
                if n == 4 {
                    out.extend_from_slice(&[(acc >> 16) as u8, (acc >> 8) as u8, acc as u8]);
                    acc = 0;
                    n = 0;
                }
            }
            None if mime => continue,
            None => return None,
        }
    }
    match n {
        0 => {}
        2 => out.push((acc >> 4) as u8),
        3 => out.extend_from_slice(&[(acc >> 10) as u8, (acc >> 2) as u8]),
        _ => return None,
    }
    if pad > 2 || (pad > 0 && (n + pad) % 4 != 0) {
        return None;
    }
    Some(out)
}

/// `Base64.getDecoder().decode`: strict alphabet, padding optional.
pub fn b64_decode(s: &str) -> Option<Vec<u8>> {
    b64_decode_inner(s, false)
}
/// `Base64.getMimeDecoder().decode`: characters outside the alphabet (line breaks, the stray `-`
/// vanilla's PEM slicing leaves behind) are skipped.
pub fn b64_decode_mime(s: &str) -> Option<Vec<u8>> {
    b64_decode_inner(s, true)
}

pub fn hex(b: &[u8]) -> String {
    let mut s = String::with_capacity(b.len() * 2);
    for x in b {
        s.push(char::from_digit((x >> 4) as u32, 16).unwrap());
        s.push(char::from_digit((x & 15) as u32, 16).unwrap());
    }
    s
}
pub fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len() / 2).map(|i| u8::from_str_radix(s.get(2 * i..2 * i + 2)?, 16).ok()).collect()
}

/// `UndashedUuid.toString`: 32 lowercase hex digits.
pub fn undashed_uuid(u: u128) -> String {
    format!("{u:032x}")
}
/// Dashed or undashed UUID text → value.
pub fn parse_uuid(s: &str) -> Option<u128> {
    let h: String = s.chars().filter(|c| *c != '-').collect();
    if h.len() != 32 {
        return None;
    }
    u128::from_str_radix(&h, 16).ok()
}
pub fn dashed_uuid(u: u128) -> String {
    let h = undashed_uuid(u);
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}
/// `UUID.randomUUID()`: version 4, IETF variant, from the OS CSPRNG.
pub fn random_uuid() -> u128 {
    use rand::RngCore;
    let mut b = [0u8; 16];
    rand::rngs::OsRng.fill_bytes(&mut b);
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    u128::from_be_bytes(b)
}

/// A JSON string literal exactly as Gson's default (HTML-safe) `JsonWriter` emits it. authlib
/// serialises its request bodies with a default `Gson`, so `<`, `>`, `&`, `=` and `'` become
/// `\uXXXX` escapes.
pub fn gson_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\u{c}' => out.push_str("\\f"),
            '<' => out.push_str("\\u003c"),
            '>' => out.push_str("\\u003e"),
            '&' => out.push_str("\\u0026"),
            '=' => out.push_str("\\u003d"),
            '\'' => out.push_str("\\u0027"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instant_parse_and_millis() {
        let i = Instant::parse("2099-03-04T05:06:07.891234Z").unwrap();
        assert_eq!(i.to_millis(), 4076283967891);
        assert_eq!(i.nanos, 891_234_000);
        assert_eq!(Instant::parse("1970-01-01T00:00:00Z").unwrap(), Instant::EPOCH);
        assert_eq!(Instant::parse("1969-12-31T23:59:59.999999999Z").unwrap().to_millis(), -1);
        assert_eq!(Instant::parse("2022-04-30T02:11:32.174783069+02:00").unwrap(), Instant::parse("2022-04-30T00:11:32.174783069Z").unwrap());
        assert_eq!(Instant::parse("2024-02-29T12:00:00Z").unwrap().secs, 1709208000);
        assert!(Instant::parse("2023-02-29T12:00:00Z").is_none());
        assert!(Instant::parse("2023-01-01 12:00:00Z").is_none());
        assert!(Instant::parse("2023-01-01T12:00:00").is_none());
        assert_eq!(Instant::from_millis(-1), Instant { secs: -1, nanos: 999_000_000 });
        assert_eq!(Instant::from_millis(-1).to_millis(), -1);
        assert_eq!(Instant::from_millis(-1001).epoch_second(), -2);
    }

    #[test]
    fn base64() {
        for n in 0..40usize {
            let d: Vec<u8> = (0..n as u8).map(|x| x.wrapping_mul(37)).collect();
            let e = b64_encode(&d);
            assert_eq!(b64_decode(&e).unwrap(), d);
            let wrapped: String = e.as_bytes().chunks(7).map(|c| format!("{}\n", std::str::from_utf8(c).unwrap())).collect();
            assert_eq!(b64_decode_mime(&format!("{wrapped}-")).unwrap(), d);
            assert!(n < 5 || b64_decode(&wrapped).is_none());
        }
        assert_eq!(b64_decode("aGk").unwrap(), b"hi");
        assert!(b64_decode("a").is_none());
        assert!(b64_decode("aGk=x").is_none());
    }

    #[test]
    fn gson_escapes() {
        assert_eq!(gson_string("a<b>&'=\"\\\n\u{1}é\u{2028}"), "\"a\\u003cb\\u003e\\u0026\\u0027\\u003d\\\"\\\\\\n\\u0001é\\u2028\"");
    }

    #[test]
    fn secrets_do_not_print() {
        let s = Secret::new("hunter2");
        assert_eq!(format!("{s:?} {s}"), "[redacted] [redacted]");
    }
}
