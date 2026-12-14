//! Wire primitives: the exact encodings `FriendlyByteBuf` / `ByteBufCodecs` use.
//!
//! `Rd` is a zero-copy cursor over a received frame; `Wr` appends to a reusable buffer.
//! Both are deliberately dumb and branch-light: every packet codec in `proto` is built
//! from these calls.

use std::fmt;

#[derive(Debug, Clone, PartialEq)]
pub enum WireError {
    Eof { need: usize, have: usize },
    VarIntTooBig,
    BadUtf8,
    TooLong { len: usize, max: usize },
    Bad(&'static str),
    BadOwned(String),
}

impl fmt::Display for WireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WireError::Eof { need, have } => write!(f, "unexpected end of packet (need {need}, have {have})"),
            WireError::VarIntTooBig => write!(f, "varint too big"),
            WireError::BadUtf8 => write!(f, "invalid utf-8"),
            WireError::TooLong { len, max } => write!(f, "length {len} exceeds {max}"),
            WireError::Bad(s) => write!(f, "{s}"),
            WireError::BadOwned(s) => write!(f, "{s}"),
        }
    }
}
impl std::error::Error for WireError {}

pub type Res<T> = Result<T, WireError>;

#[derive(Clone, Copy)]
pub struct Rd<'a> {
    pub buf: &'a [u8],
    pub pos: usize,
}

macro_rules! rd_be {
    ($name:ident, $t:ty, $n:expr) => {
        #[inline]
        pub fn $name(&mut self) -> Res<$t> {
            let b = self.take($n)?;
            let mut a = [0u8; $n];
            a.copy_from_slice(b);
            Ok(<$t>::from_be_bytes(a))
        }
    };
}

impl<'a> Rd<'a> {
    #[inline]
    pub fn new(buf: &'a [u8]) -> Self {
        Rd { buf, pos: 0 }
    }
    #[inline]
    pub fn remaining(&self) -> usize {
        self.buf.len() - self.pos
    }
    #[inline]
    pub fn rest(&mut self) -> &'a [u8] {
        let r = &self.buf[self.pos..];
        self.pos = self.buf.len();
        r
    }
    #[inline]
    pub fn peek_rest(&self) -> &'a [u8] {
        &self.buf[self.pos..]
    }
    #[inline]
    pub fn take(&mut self, n: usize) -> Res<&'a [u8]> {
        if self.remaining() < n {
            return Err(WireError::Eof { need: n, have: self.remaining() });
        }
        let r = &self.buf[self.pos..self.pos + n];
        self.pos += n;
        Ok(r)
    }
    #[inline]
    pub fn u8(&mut self) -> Res<u8> {
        if self.pos >= self.buf.len() {
            return Err(WireError::Eof { need: 1, have: 0 });
        }
        let b = self.buf[self.pos];
        self.pos += 1;
        Ok(b)
    }
    #[inline]
    pub fn i8(&mut self) -> Res<i8> {
        Ok(self.u8()? as i8)
    }
    #[inline]
    pub fn bool(&mut self) -> Res<bool> {
        Ok(self.u8()? != 0)
    }
    rd_be!(u16, u16, 2);
    rd_be!(i16, i16, 2);
    rd_be!(i32, i32, 4);
    rd_be!(u32, u32, 4);
    rd_be!(i64, i64, 8);
    rd_be!(u64, u64, 8);
    rd_be!(f32, f32, 4);
    rd_be!(f64, f64, 8);
    rd_be!(u128, u128, 16);

    #[inline]
    pub fn varint(&mut self) -> Res<i32> {
        // Fast path: single byte.
        let b = self.u8()?;
        if b & 0x80 == 0 {
            return Ok(b as i32);
        }
        let mut v = (b & 0x7f) as u32;
        let mut shift = 7;
        loop {
            let b = self.u8()?;
            v |= ((b & 0x7f) as u32) << shift;
            if b & 0x80 == 0 {
                return Ok(v as i32);
            }
            shift += 7;
            if shift >= 35 {
                return Err(WireError::VarIntTooBig);
            }
        }
    }
    pub fn varlong(&mut self) -> Res<i64> {
        let mut v = 0u64;
        let mut shift = 0;
        loop {
            let b = self.u8()?;
            v |= ((b & 0x7f) as u64) << shift;
            if b & 0x80 == 0 {
                return Ok(v as i64);
            }
            shift += 7;
            if shift >= 70 {
                return Err(WireError::VarIntTooBig);
            }
        }
    }
    /// A varint used as a collection length / index (must be non-negative).
    #[inline]
    pub fn len(&mut self) -> Res<usize> {
        let v = self.varint()?;
        if v < 0 {
            return Err(WireError::Bad("negative length"));
        }
        Ok(v as usize)
    }
    pub fn str(&mut self) -> Res<&'a str> {
        let n = self.len()?;
        let b = self.take(n)?;
        std::str::from_utf8(b).map_err(|_| WireError::BadUtf8)
    }
    pub fn string(&mut self) -> Res<String> {
        // Java reads modified-ish UTF-8 leniently; fall back to lossy.
        let n = self.len()?;
        let b = self.take(n)?;
        Ok(match std::str::from_utf8(b) {
            Ok(s) => s.to_owned(),
            Err(_) => String::from_utf8_lossy(b).into_owned(),
        })
    }
    pub fn bytes(&mut self) -> Res<&'a [u8]> {
        let n = self.len()?;
        self.take(n)
    }
    #[inline]
    pub fn uuid(&mut self) -> Res<u128> {
        self.u128()
    }
    #[inline]
    pub fn block_pos(&mut self) -> Res<BlockPos> {
        Ok(BlockPos::from_long(self.i64()?))
    }
    pub fn opt<T>(&mut self, f: impl FnOnce(&mut Self) -> Res<T>) -> Res<Option<T>> {
        if self.bool()? {
            Ok(Some(f(self)?))
        } else {
            Ok(None)
        }
    }
    pub fn vec<T>(&mut self, mut f: impl FnMut(&mut Self) -> Res<T>) -> Res<Vec<T>> {
        let n = self.len()?;
        // Guard against hostile lengths: never pre-allocate more than the bytes left.
        let mut v = Vec::with_capacity(n.min(self.remaining()));
        for _ in 0..n {
            v.push(f(self)?);
        }
        Ok(v)
    }
    /// `FriendlyByteBuf.readBitSet`: varint count of longs.
    pub fn bitset(&mut self) -> Res<Vec<u64>> {
        self.vec(|r| r.u64())
    }
    /// `readFixedBitSet(n)`: ceil(n/8) bytes, little-endian bit order.
    pub fn fixed_bitset(&mut self, bits: usize) -> Res<&'a [u8]> {
        self.take(bits.div_ceil(8))
    }
    /// `ByteBufCodecs.VAR_LONG`-free quantised angle byte.
    #[inline]
    pub fn angle(&mut self) -> Res<i8> {
        self.i8()
    }
}

#[derive(Default, Clone)]
pub struct Wr {
    pub buf: Vec<u8>,
}

impl Wr {
    #[inline]
    pub fn new() -> Self {
        Wr { buf: Vec::with_capacity(64) }
    }
    #[inline]
    pub fn clear(&mut self) {
        self.buf.clear()
    }
    #[inline]
    pub fn u8(&mut self, v: u8) {
        self.buf.push(v)
    }
    #[inline]
    pub fn i8(&mut self, v: i8) {
        self.buf.push(v as u8)
    }
    #[inline]
    pub fn bool(&mut self, v: bool) {
        self.buf.push(v as u8)
    }
    #[inline]
    pub fn u16(&mut self, v: u16) {
        self.buf.extend_from_slice(&v.to_be_bytes())
    }
    #[inline]
    pub fn i16(&mut self, v: i16) {
        self.buf.extend_from_slice(&v.to_be_bytes())
    }
    #[inline]
    pub fn i32(&mut self, v: i32) {
        self.buf.extend_from_slice(&v.to_be_bytes())
    }
    #[inline]
    pub fn i64(&mut self, v: i64) {
        self.buf.extend_from_slice(&v.to_be_bytes())
    }
    #[inline]
    pub fn u64(&mut self, v: u64) {
        self.buf.extend_from_slice(&v.to_be_bytes())
    }
    #[inline]
    pub fn f32(&mut self, v: f32) {
        self.buf.extend_from_slice(&v.to_be_bytes())
    }
    #[inline]
    pub fn f64(&mut self, v: f64) {
        self.buf.extend_from_slice(&v.to_be_bytes())
    }
    #[inline]
    pub fn uuid(&mut self, v: u128) {
        self.buf.extend_from_slice(&v.to_be_bytes())
    }
    #[inline]
    pub fn varint(&mut self, v: i32) {
        let mut v = v as u32;
        while v >= 0x80 {
            self.buf.push((v as u8) | 0x80);
            v >>= 7;
        }
        self.buf.push(v as u8);
    }
    pub fn varlong(&mut self, v: i64) {
        let mut v = v as u64;
        while v >= 0x80 {
            self.buf.push((v as u8) | 0x80);
            v >>= 7;
        }
        self.buf.push(v as u8);
    }
    #[inline]
    pub fn str(&mut self, s: &str) {
        self.varint(s.len() as i32);
        self.buf.extend_from_slice(s.as_bytes());
    }
    #[inline]
    pub fn bytes(&mut self, b: &[u8]) {
        self.varint(b.len() as i32);
        self.buf.extend_from_slice(b);
    }
    #[inline]
    pub fn raw(&mut self, b: &[u8]) {
        self.buf.extend_from_slice(b);
    }
    #[inline]
    pub fn block_pos(&mut self, p: BlockPos) {
        self.i64(p.as_long())
    }
    pub fn opt<T>(&mut self, v: &Option<T>, f: impl FnOnce(&mut Self, &T)) {
        match v {
            Some(x) => {
                self.bool(true);
                f(self, x)
            }
            None => self.bool(false),
        }
    }
    pub fn vec<T>(&mut self, v: &[T], mut f: impl FnMut(&mut Self, &T)) {
        self.varint(v.len() as i32);
        for x in v {
            f(self, x);
        }
    }
    pub fn bitset(&mut self, v: &[u64]) {
        self.varint(v.len() as i32);
        for x in v {
            self.u64(*x);
        }
    }
}

#[inline]
pub fn varint_len(v: i32) -> usize {
    let v = v as u32;
    if v < 1 << 7 {
        1
    } else if v < 1 << 14 {
        2
    } else if v < 1 << 21 {
        3
    } else if v < 1 << 28 {
        4
    } else {
        5
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, PartialOrd, Ord)]
pub struct BlockPos {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl BlockPos {
    #[inline]
    pub const fn new(x: i32, y: i32, z: i32) -> Self {
        BlockPos { x, y, z }
    }
    /// `BlockPos.of(long)`: x:26 | z:26 | y:12, sign-extended.
    #[inline]
    pub fn from_long(l: i64) -> Self {
        BlockPos { x: (l >> 38) as i32, y: (l << 52 >> 52) as i32, z: (l << 26 >> 38) as i32 }
    }
    #[inline]
    pub fn as_long(self) -> i64 {
        ((self.x as i64 & 0x3FF_FFFF) << 38) | ((self.z as i64 & 0x3FF_FFFF) << 12) | (self.y as i64 & 0xFFF)
    }
    #[inline]
    pub fn offset(self, dx: i32, dy: i32, dz: i32) -> Self {
        BlockPos { x: self.x + dx, y: self.y + dy, z: self.z + dz }
    }
}

pub fn fmt_uuid(u: u128) -> String {
    let h = format!("{u:032x}");
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

pub fn parse_uuid(s: &str) -> Option<u128> {
    let h: String = s.chars().filter(|c| *c != '-').collect();
    if h.len() != 32 {
        return None;
    }
    u128::from_str_radix(&h, 16).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn varint_roundtrip() {
        for v in [0, 1, 127, 128, 255, 25565, 2097151, i32::MAX, -1, i32::MIN] {
            let mut w = Wr::new();
            w.varint(v);
            assert_eq!(w.buf.len(), varint_len(v));
            assert_eq!(Rd::new(&w.buf).varint().unwrap(), v);
        }
    }
    #[test]
    fn blockpos_roundtrip() {
        for p in [BlockPos::new(0, 0, 0), BlockPos::new(-1, -64, -1), BlockPos::new(30_000_000, 319, -30_000_000)] {
            assert_eq!(BlockPos::from_long(p.as_long()), p);
        }
    }
}
