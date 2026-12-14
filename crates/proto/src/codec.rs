//! Codec building blocks.
//!
//! [`C`] is the Rust twin of Mojang's `StreamCodec`: a *marker type* describes one wire
//! encoding and names the Rust value it produces (`type T`). Types with a single canonical
//! encoding (`bool`, `String`, `BlockPos`, every packet struct, ...) are their own marker;
//! ambiguous ones get explicit markers (`VarInt` vs `I32`, `VarLong` vs `i64`, ...).
//!
//! Every codec takes the [`Version`] so nested layouts can differ per game version.

use golem::nbt::{write_nbt, NbtRd, Tag};
use golem::version::Version;
use golem::wire::{BlockPos, Rd, Res, WireError, Wr};
use std::marker::PhantomData;

pub trait C {
    type T;
    fn dec(r: &mut Rd, v: Version) -> Res<Self::T>;
    fn enc(t: &Self::T, w: &mut Wr, v: Version);
}

#[inline]
pub fn bad<T>(s: &'static str) -> Res<T> {
    Err(WireError::Bad(s))
}

/// Defines a plain struct whose wire form is its fields in order.
#[macro_export]
macro_rules! pk {
    ($(#[$m:meta])* $name:ident { $($(#[$fm:meta])* $f:ident : $c:ty),* $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Debug, PartialEq)]
        pub struct $name { $($(#[$fm])* pub $f: <$c as $crate::codec::C>::T),* }
        impl $crate::codec::C for $name {
            type T = Self;
            #[allow(unused_variables)]
            fn dec(r: &mut ::golem::wire::Rd, v: ::golem::version::Version) -> ::golem::wire::Res<Self> {
                Ok($name { $($f: <$c as $crate::codec::C>::dec(r, v)?),* })
            }
            #[allow(unused_variables)]
            fn enc(t: &Self, w: &mut ::golem::wire::Wr, v: ::golem::version::Version) {
                $(<$c as $crate::codec::C>::enc(&t.$f, w, v);)*
            }
        }
    };
}

/// Defines a fieldless enum sent as a varint id (`ByteBufCodecs.idMapper` / `writeEnum`).
#[macro_export]
macro_rules! en {
    ($(#[$m:meta])* $name:ident { $($var:ident = $id:expr),* $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $name { $($var = $id),* }
        impl $name {
            pub fn from_id(id: i32) -> Option<Self> {
                match id { $($id => Some($name::$var),)* _ => None }
            }
            pub fn id(self) -> i32 { self as i32 }
        }
        impl $crate::codec::C for $name {
            type T = Self;
            fn dec(r: &mut ::golem::wire::Rd, _v: ::golem::version::Version) -> ::golem::wire::Res<Self> {
                let id = r.varint()?;
                Self::from_id(id).ok_or(::golem::wire::WireError::Bad(concat!("bad ", stringify!($name), " id")))
            }
            fn enc(t: &Self, w: &mut ::golem::wire::Wr, _v: ::golem::version::Version) {
                w.varint(*t as i32)
            }
        }
    };
}

macro_rules! prim {
    ($t:ty, $rd:ident, $wr:ident) => {
        impl C for $t {
            type T = $t;
            #[inline]
            fn dec(r: &mut Rd, _v: Version) -> Res<$t> {
                r.$rd()
            }
            #[inline]
            fn enc(t: &$t, w: &mut Wr, _v: Version) {
                w.$wr(*t)
            }
        }
    };
}
prim!(bool, bool, bool);
prim!(u8, u8, u8);
prim!(i8, i8, i8);
prim!(i16, i16, i16);
prim!(u16, u16, u16);
prim!(i64, i64, i64);
prim!(f32, f32, f32);
prim!(f64, f64, f64);
prim!(BlockPos, block_pos, block_pos);

macro_rules! marker {
    ($(#[$m:meta])* $name:ident, $t:ty, |$r:ident| $dec:expr, |$x:ident, $w:ident| $enc:expr) => {
        $(#[$m])*
        pub struct $name;
        impl C for $name {
            type T = $t;
            #[inline]
            fn dec($r: &mut Rd, _v: Version) -> Res<$t> {
                $dec
            }
            #[inline]
            fn enc($x: &$t, $w: &mut Wr, _v: Version) {
                $enc
            }
        }
    };
}
marker!(VarInt, i32, |r| r.varint(), |x, w| w.varint(*x));
marker!(VarLong, i64, |r| r.varlong(), |x, w| w.varlong(*x));
marker!(I32, i32, |r| r.i32(), |x, w| w.i32(*x));
marker!(Uuid, u128, |r| r.uuid(), |x, w| w.uuid(*x));
marker!(
    /// `ByteBufCodecs.OPTIONAL_VAR_INT`: 0 = absent, otherwise value + 1.
    OptVarInt, Option<i32>,
    |r| { let i = r.varint()?; Ok(if i == 0 { None } else { Some(i.wrapping_sub(1)) }) },
    |x, w| w.varint(match x { Some(i) => i.wrapping_add(1), None => 0 })
);
marker!(
    /// "id + 1" entity reference used by damage events etc. (-1 = none).
    VarIntPlus1, i32,
    |r| Ok(r.varint()?.wrapping_sub(1)),
    |x, w| w.varint(x.wrapping_add(1))
);
marker!(
    /// Unsigned short read as an int (`readUnsignedShort`).
    U16AsI32, i32,
    |r| Ok(r.u16()? as i32),
    |x, w| w.u16(*x as u16)
);
marker!(
    /// Length-prefixed byte array.
    Bytes, Vec<u8>,
    |r| Ok(r.bytes()?.to_vec()),
    |x, w| w.bytes(x)
);
marker!(
    /// All remaining bytes of the frame (custom payload bodies).
    Rest, Vec<u8>,
    |r| Ok(r.rest().to_vec()),
    |x, w| w.raw(x)
);
marker!(
    /// `readVarIntArray`.
    VarIntArr, Vec<i32>,
    |r| r.vec(|r| r.varint()),
    |x, w| w.vec(x, |w, i| w.varint(*i))
);
marker!(
    /// `readLongArray`.
    LongArr, Vec<i64>,
    |r| r.vec(|r| r.i64()),
    |x, w| w.vec(x, |w, i| w.i64(*i))
);
marker!(
    /// `FriendlyByteBuf.readBitSet`: a long array.
    BitSetLongs, Vec<u64>,
    |r| r.bitset(),
    |x, w| w.bitset(x)
);
marker!(
    /// Network NBT that may be absent (`End` tag => `None`).
    OptNbt, Option<Tag>,
    |r| { let t = r.nbt()?; Ok(if matches!(t, Tag::End) { None } else { Some(t) }) },
    |x, w| match x { Some(t) => write_nbt(w, t), None => w.u8(0) }
);

impl C for String {
    type T = String;
    #[inline]
    fn dec(r: &mut Rd, _v: Version) -> Res<String> {
        Ok(r.str()?.to_owned())
    }
    #[inline]
    fn enc(t: &String, w: &mut Wr, _v: Version) {
        w.str(t)
    }
}

/// Non-null network NBT. Text components travel in this form.
impl C for Tag {
    type T = Tag;
    fn dec(r: &mut Rd, _v: Version) -> Res<Tag> {
        let t = r.nbt()?;
        if matches!(t, Tag::End) {
            return bad("unexpected null nbt");
        }
        Ok(t)
    }
    fn enc(t: &Tag, w: &mut Wr, _v: Version) {
        write_nbt(w, t)
    }
}

/// `ByteBufCodecs.BIT_SET` (26.3+): a byte array holding the bitset little-endian.
/// Exposed as longs like [`BitSetLongs`].
pub struct BitSetBytes;
impl C for BitSetBytes {
    type T = Vec<u64>;
    fn dec(r: &mut Rd, _v: Version) -> Res<Vec<u64>> {
        let b = r.bytes()?;
        Ok(b.chunks(8)
            .map(|c| {
                let mut a = [0u8; 8];
                a[..c.len()].copy_from_slice(c);
                u64::from_le_bytes(a)
            })
            .collect())
    }
    fn enc(t: &Vec<u64>, w: &mut Wr, _v: Version) {
        // BitSet.toByteArray(): minimal little-endian byte form.
        let mut bytes: Vec<u8> = t.iter().flat_map(|l| l.to_le_bytes()).collect();
        while bytes.last() == Some(&0) {
            bytes.pop();
        }
        w.bytes(&bytes)
    }
}

/// The bitset codec composite packets use: long array up to 26.2, byte array from 26.3.
pub struct BitSetV;
impl C for BitSetV {
    type T = Vec<u64>;
    fn dec(r: &mut Rd, v: Version) -> Res<Vec<u64>> {
        if v >= Version::V26_3 {
            BitSetBytes::dec(r, v)
        } else {
            BitSetLongs::dec(r, v)
        }
    }
    fn enc(t: &Vec<u64>, w: &mut Wr, v: Version) {
        if v >= Version::V26_3 {
            BitSetBytes::enc(t, w, v)
        } else {
            BitSetLongs::enc(t, w, v)
        }
    }
}

/// `boolean` + value.
pub struct Opt<X>(PhantomData<X>);
impl<X: C> C for Opt<X> {
    type T = Option<X::T>;
    #[inline]
    fn dec(r: &mut Rd, v: Version) -> Res<Self::T> {
        if r.bool()? {
            Ok(Some(X::dec(r, v)?))
        } else {
            Ok(None)
        }
    }
    #[inline]
    fn enc(t: &Self::T, w: &mut Wr, v: Version) {
        match t {
            Some(x) => {
                w.bool(true);
                X::enc(x, w, v)
            }
            None => w.bool(false),
        }
    }
}

/// varint count + elements.
pub struct List<X>(PhantomData<X>);
impl<X: C> C for List<X> {
    type T = Vec<X::T>;
    fn dec(r: &mut Rd, v: Version) -> Res<Self::T> {
        let n = r.len()?;
        let mut out = Vec::with_capacity(n.min(r.remaining()));
        for _ in 0..n {
            out.push(X::dec(r, v)?);
        }
        Ok(out)
    }
    fn enc(t: &Self::T, w: &mut Wr, v: Version) {
        w.varint(t.len() as i32);
        for x in t {
            X::enc(x, w, v);
        }
    }
}

/// varint count + (key, value) pairs, kept in wire order.
pub struct Map<K, V>(PhantomData<(K, V)>);
impl<K: C, V: C> C for Map<K, V> {
    type T = Vec<(K::T, V::T)>;
    fn dec(r: &mut Rd, v: Version) -> Res<Self::T> {
        let n = r.len()?;
        let mut out = Vec::with_capacity(n.min(r.remaining()));
        for _ in 0..n {
            let k = K::dec(r, v)?;
            let val = V::dec(r, v)?;
            out.push((k, val));
        }
        Ok(out)
    }
    fn enc(t: &Self::T, w: &mut Wr, v: Version) {
        w.varint(t.len() as i32);
        for (k, val) in t {
            K::enc(k, w, v);
            V::enc(val, w, v);
        }
    }
}

/// `ByteBufCodecs.either`: `true` => left, `false` => right.
#[derive(Clone, Debug, PartialEq)]
pub enum Either<L, R> {
    Left(L),
    Right(R),
}
pub struct EitherC<L, R>(PhantomData<(L, R)>);
impl<L: C, R: C> C for EitherC<L, R> {
    type T = Either<L::T, R::T>;
    fn dec(r: &mut Rd, v: Version) -> Res<Self::T> {
        if r.bool()? {
            Ok(Either::Left(L::dec(r, v)?))
        } else {
            Ok(Either::Right(R::dec(r, v)?))
        }
    }
    fn enc(t: &Self::T, w: &mut Wr, v: Version) {
        match t {
            Either::Left(x) => {
                w.bool(true);
                L::enc(x, w, v)
            }
            Either::Right(x) => {
                w.bool(false);
                R::enc(x, w, v)
            }
        }
    }
}

/// `N` raw bytes, no length prefix.
pub struct Fixed<const N: usize>;
impl<const N: usize> C for Fixed<N> {
    type T = [u8; N];
    fn dec(r: &mut Rd, _v: Version) -> Res<[u8; N]> {
        let mut a = [0u8; N];
        a.copy_from_slice(r.take(N)?);
        Ok(a)
    }
    fn enc(t: &[u8; N], w: &mut Wr, _v: Version) {
        w.raw(t)
    }
}

/// Exactly `N` elements, no count (`fixedSizeList`, hand-rolled loops).
pub struct Arr<X, const N: usize>(PhantomData<X>);
impl<X: C, const N: usize> C for Arr<X, N> {
    type T = Vec<X::T>;
    fn dec(r: &mut Rd, v: Version) -> Res<Self::T> {
        (0..N).map(|_| X::dec(r, v)).collect()
    }
    fn enc(t: &Self::T, w: &mut Wr, v: Version) {
        for x in t {
            X::enc(x, w, v);
        }
    }
}

/// `ByteBufCodecs.holder(registry, direct)`: 0 => inline value, otherwise registry id + 1.
#[derive(Clone, Debug, PartialEq)]
pub enum Holder<D> {
    Ref(i32),
    Direct(D),
}
pub struct HolderC<D>(PhantomData<D>);
impl<D: C> C for HolderC<D> {
    type T = Holder<D::T>;
    fn dec(r: &mut Rd, v: Version) -> Res<Self::T> {
        let id = r.varint()?;
        if id == 0 {
            Ok(Holder::Direct(D::dec(r, v)?))
        } else {
            Ok(Holder::Ref(id - 1))
        }
    }
    fn enc(t: &Self::T, w: &mut Wr, v: Version) {
        match t {
            Holder::Ref(id) => w.varint(id + 1),
            Holder::Direct(d) => {
                w.varint(0);
                D::enc(d, w, v)
            }
        }
    }
}

/// `ByteBufCodecs.holderSet(registry)`: 0 => tag name, otherwise count + 1 followed by ids.
#[derive(Clone, Debug, PartialEq)]
pub enum HolderSet {
    Tag(String),
    Ids(Vec<i32>),
}
impl C for HolderSet {
    type T = HolderSet;
    fn dec(r: &mut Rd, _v: Version) -> Res<HolderSet> {
        let n = r.varint()? - 1;
        if n == -1 {
            return Ok(HolderSet::Tag(r.str()?.to_owned()));
        }
        if n < 0 {
            return bad("negative holder set size");
        }
        let mut ids = Vec::with_capacity((n as usize).min(r.remaining()));
        for _ in 0..n {
            ids.push(r.varint()?);
        }
        Ok(HolderSet::Ids(ids))
    }
    fn enc(t: &HolderSet, w: &mut Wr, _v: Version) {
        match t {
            HolderSet::Tag(s) => {
                w.varint(0);
                w.str(s)
            }
            HolderSet::Ids(ids) => {
                w.varint(ids.len() as i32 + 1);
                for i in ids {
                    w.varint(*i);
                }
            }
        }
    }
}

/// A codec wrapped in a varint byte length (`ByteBufCodecs.lengthPrefixed`).
pub struct LenPrefixed<X>(PhantomData<X>);
impl<X: C> C for LenPrefixed<X> {
    type T = X::T;
    fn dec(r: &mut Rd, v: Version) -> Res<Self::T> {
        let b = r.bytes()?;
        let mut inner = Rd::new(b);
        // Vanilla does not require the slice to be fully consumed.
        X::dec(&mut inner, v)
    }
    fn enc(t: &Self::T, w: &mut Wr, v: Version) {
        let mut tmp = Wr::new();
        X::enc(t, &mut tmp, v);
        w.bytes(&tmp.buf)
    }
}

/// Decode a whole frame body with `X`, requiring every byte to be consumed.
pub fn decode_exact<X: C>(body: &[u8], v: Version) -> Res<X::T> {
    let mut r = Rd::new(body);
    let x = X::dec(&mut r, v)?;
    if r.remaining() != 0 {
        return Err(WireError::BadOwned(format!("{} trailing bytes", r.remaining())));
    }
    Ok(x)
}
