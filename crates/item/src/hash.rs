//! Port of `net.minecraft.util.HashOps` (the `DynamicOps<HashCode>` the client encodes component
//! values into to build `HashedStack`s), with CRC32C as the hash function.
//!
//! The Codec side of a value is first built as an [`HVal`] tree — exactly the sequence of
//! `DynamicOps.create*` calls the game's Codec makes — and then folded bottom-up into a 32-bit
//! hash the way `HashOps` does. Keeping the tree makes mismatches debuggable (`HVal::dump`).

use golem::nbt::Tag;
use std::borrow::Cow;
use std::fmt::Write;

#[derive(Clone, Debug, PartialEq)]
pub enum HVal {
    /// `ops.empty()`
    Empty,
    Bool(bool),
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    Str(Cow<'static, str>),
    List(Vec<HVal>),
    /// Entries in insertion order; `HashOps` sorts them by (key hash, value hash) when hashing.
    Map(Vec<(HVal, HVal)>),
    ByteArr(Vec<i8>),
    IntArr(Vec<i32>),
    LongArr(Vec<i64>),
}

#[inline]
fn crc(bytes: &[u8]) -> u32 {
    crc32c::crc32c(bytes)
}

impl HVal {
    #[inline]
    pub fn str(s: impl Into<Cow<'static, str>>) -> HVal {
        HVal::Str(s.into())
    }
    pub fn empty_map() -> HVal {
        HVal::Map(Vec::new())
    }

    /// `HashCode.asInt()` of this value under `HashOps.CRC32C_INSTANCE`.
    pub fn hash(&self) -> u32 {
        match self {
            HVal::Empty => crc(&[1]),
            HVal::Bool(b) => crc(&[13, *b as u8]),
            HVal::Byte(v) => crc(&[6, *v as u8]),
            HVal::Short(v) => {
                let b = v.to_le_bytes();
                crc(&[7, b[0], b[1]])
            }
            HVal::Int(v) => {
                let mut a = [8u8; 5];
                a[1..].copy_from_slice(&v.to_le_bytes());
                crc(&a)
            }
            HVal::Long(v) => {
                let mut a = [9u8; 9];
                a[1..].copy_from_slice(&v.to_le_bytes());
                crc(&a)
            }
            HVal::Float(v) => {
                let mut a = [10u8; 5];
                a[1..].copy_from_slice(&v.to_bits().to_le_bytes());
                crc(&a)
            }
            HVal::Double(v) => {
                let mut a = [11u8; 9];
                a[1..].copy_from_slice(&v.to_bits().to_le_bytes());
                crc(&a)
            }
            HVal::Str(s) => hash_str(s),
            HVal::List(v) => {
                let mut buf = Vec::with_capacity(2 + v.len() * 4);
                buf.push(4);
                for e in v {
                    buf.extend_from_slice(&e.hash().to_le_bytes());
                }
                buf.push(5);
                crc(&buf)
            }
            HVal::Map(v) => {
                let mut pairs: Vec<(u32, u32)> = v.iter().map(|(k, x)| (k.hash(), x.hash())).collect();
                // Comparator.comparingLong(HashCode::padToLong): unsigned order, key first then value.
                pairs.sort_unstable();
                let mut buf = Vec::with_capacity(2 + pairs.len() * 8);
                buf.push(2);
                for (k, x) in pairs {
                    buf.extend_from_slice(&k.to_le_bytes());
                    buf.extend_from_slice(&x.to_le_bytes());
                }
                buf.push(3);
                crc(&buf)
            }
            HVal::ByteArr(v) => {
                let mut buf = Vec::with_capacity(2 + v.len());
                buf.push(14);
                buf.extend(v.iter().map(|b| *b as u8));
                buf.push(15);
                crc(&buf)
            }
            HVal::IntArr(v) => {
                let mut buf = Vec::with_capacity(2 + v.len() * 4);
                buf.push(16);
                for x in v {
                    buf.extend_from_slice(&x.to_le_bytes());
                }
                buf.push(17);
                crc(&buf)
            }
            HVal::LongArr(v) => {
                let mut buf = Vec::with_capacity(2 + v.len() * 8);
                buf.push(18);
                for x in v {
                    buf.extend_from_slice(&x.to_le_bytes());
                }
                buf.push(19);
                crc(&buf)
            }
        }
    }

    /// `NbtOps.convertTo(HashOps, tag)`: how raw NBT (custom data, entity data, ...) is hashed.
    /// Lists unwrap `{"": x}` wrapper compounds exactly like `ListTag` does when it is read.
    pub fn from_nbt(t: &Tag) -> HVal {
        match t {
            Tag::End => HVal::Empty,
            Tag::Byte(v) => HVal::Byte(*v),
            Tag::Short(v) => HVal::Short(*v),
            Tag::Int(v) => HVal::Int(*v),
            Tag::Long(v) => HVal::Long(*v),
            Tag::Float(v) => HVal::Float(*v),
            Tag::Double(v) => HVal::Double(*v),
            Tag::ByteArray(v) => HVal::ByteArr(v.clone()),
            Tag::String(s) => HVal::Str(Cow::Owned(s.clone())),
            Tag::List(v) => HVal::List(v.iter().map(|e| HVal::from_nbt(unwrap_list_element(e))).collect()),
            Tag::Compound(v) => HVal::Map(v.iter().map(|(k, x)| (HVal::Str(Cow::Owned(k.clone())), HVal::from_nbt(x))).collect()),
            Tag::IntArray(v) => HVal::IntArr(v.clone()),
            Tag::LongArray(v) => HVal::LongArr(v.clone()),
        }
    }

    /// SNBT-like rendering, comparable by eye with the game's `NbtOps` output of the same Codec.
    pub fn dump(&self) -> String {
        let mut s = String::new();
        self.dump_into(&mut s);
        s
    }
    fn dump_into(&self, s: &mut String) {
        match self {
            HVal::Empty => s.push_str("<empty>"),
            HVal::Bool(b) => {
                let _ = write!(s, "{b}");
            }
            HVal::Byte(v) => {
                let _ = write!(s, "{v}b");
            }
            HVal::Short(v) => {
                let _ = write!(s, "{v}s");
            }
            HVal::Int(v) => {
                let _ = write!(s, "{v}");
            }
            HVal::Long(v) => {
                let _ = write!(s, "{v}L");
            }
            HVal::Float(v) => {
                let _ = write!(s, "{v:?}f");
            }
            HVal::Double(v) => {
                let _ = write!(s, "{v:?}d");
            }
            HVal::Str(v) => {
                let _ = write!(s, "{v:?}");
            }
            HVal::List(v) => {
                s.push('[');
                for (i, e) in v.iter().enumerate() {
                    if i > 0 {
                        s.push(',');
                    }
                    e.dump_into(s);
                }
                s.push(']');
            }
            HVal::Map(v) => {
                let mut idx: Vec<usize> = (0..v.len()).collect();
                idx.sort_by_key(|i| match &v[*i].0 {
                    HVal::Str(k) => k.to_string(),
                    o => o.dump(),
                });
                s.push('{');
                for (n, i) in idx.into_iter().enumerate() {
                    if n > 0 {
                        s.push(',');
                    }
                    match &v[i].0 {
                        HVal::Str(k) => s.push_str(k),
                        o => o.dump_into(s),
                    }
                    s.push(':');
                    v[i].1.dump_into(s);
                }
                s.push('}');
            }
            HVal::ByteArr(v) => {
                let _ = write!(s, "[B;{v:?}]");
            }
            HVal::IntArr(v) => {
                let _ = write!(s, "[I;{v:?}]");
            }
            HVal::LongArr(v) => {
                let _ = write!(s, "[L;{v:?}]");
            }
        }
    }
}

/// `ListTag.tryUnwrap`: a compound with the single key `""` inside a list stands for its value
/// (that is how heterogeneous lists travel on the wire).
#[inline]
pub fn unwrap_list_element(t: &Tag) -> &Tag {
    if let Tag::Compound(v) = t {
        if v.len() == 1 && v[0].0.is_empty() {
            return &v[0].1;
        }
    }
    t
}

/// `createString`: tag, `value.length()` (UTF-16 units) as LE int, then `putUnencodedChars`.
pub fn hash_str(s: &str) -> u32 {
    let mut buf = Vec::with_capacity(5 + s.len() * 2);
    buf.push(12);
    buf.extend_from_slice(&[0; 4]);
    let mut n = 0u32;
    for u in s.encode_utf16() {
        buf.extend_from_slice(&u.to_le_bytes());
        n += 1;
    }
    buf[1..5].copy_from_slice(&n.to_le_bytes());
    crc(&buf)
}

/// Builder for `RecordCodecBuilder`-style maps.
#[derive(Default)]
pub struct MapB(pub Vec<(HVal, HVal)>);

impl MapB {
    #[inline]
    pub fn new() -> Self {
        MapB(Vec::new())
    }
    /// `fieldOf(name)`
    #[inline]
    pub fn f(mut self, name: &'static str, v: HVal) -> Self {
        self.0.push((HVal::Str(Cow::Borrowed(name)), v));
        self
    }
    /// `optionalFieldOf(name)` over an `Optional`.
    #[inline]
    pub fn opt(mut self, name: &'static str, v: Option<HVal>) -> Self {
        if let Some(v) = v {
            self.0.push((HVal::Str(Cow::Borrowed(name)), v));
        }
        self
    }
    /// `optionalFieldOf(name, default)`: omitted when the value equals the default.
    #[inline]
    pub fn def(mut self, name: &'static str, is_default: bool, v: impl FnOnce() -> HVal) -> Self {
        if !is_default {
            self.0.push((HVal::Str(Cow::Borrowed(name)), v()));
        }
        self
    }
    /// A key that is not a static string (dispatched / unbounded maps).
    #[inline]
    pub fn kv(mut self, k: HVal, v: HVal) -> Self {
        self.0.push((k, v));
        self
    }
    /// Splices a `MapCodec` (`.forGetter` of a map codec without `fieldOf`).
    #[inline]
    pub fn merge(mut self, other: MapB) -> Self {
        self.0.extend(other.0);
        self
    }
    #[inline]
    pub fn build(self) -> HVal {
        HVal::Map(self.0)
    }
}

/// `Float.equals`: bit equality with NaNs canonicalised (so `0.0 != -0.0`, `NaN == NaN`).
#[inline]
pub fn feq(a: f32, b: f32) -> bool {
    (a.is_nan() && b.is_nan()) || a.to_bits() == b.to_bits()
}
#[inline]
pub fn deq(a: f64, b: f64) -> bool {
    (a.is_nan() && b.is_nan()) || a.to_bits() == b.to_bits()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn known_hashes() {
        // Values taken from the real client (golden debug dump, 26.2): custom_name "Plain" / "".
        assert_eq!(HVal::str("Plain").hash() as i32, 2029325058);
        assert_eq!(HVal::str("").hash() as i32, 1615905556);
    }
}
