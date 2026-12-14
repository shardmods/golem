//! Shared wire/codec building blocks: the `Wire` (StreamCodec) and `Hv` (Codec -> HashOps)
//! traits, holders, holder sets, identifiers, sound events.

use crate::hash::{HVal, MapB};
use crate::reg::{En, Reg, Registries};
use golem::nbt::{write_nbt, NbtRd, Tag};
use golem::version::Version;
use golem::wire::{Rd, Res, WireError, Wr};
use std::borrow::Cow;
use std::cell::{Cell, RefCell};

/// A value with a `StreamCodec`.
pub trait Wire: Sized {
    fn dec(r: &mut Rd, v: Version) -> Res<Self>;
    fn enc(&self, w: &mut Wr, v: Version);
}

/// Context for the Codec side (`RegistryOps<HashCode>` in the game).
pub struct HashCx<'a> {
    pub v: Version,
    pub regs: &'a Registries,
    err: RefCell<Option<String>>,
    inexact: Cell<bool>,
}

impl<'a> HashCx<'a> {
    pub fn new(regs: &'a Registries) -> Self {
        HashCx { v: regs.version, regs, err: RefCell::new(None), inexact: Cell::new(false) }
    }
    /// Records an encoding failure (the real client throws here) and returns a placeholder.
    pub fn fail(&self, msg: impl Into<String>) -> HVal {
        let mut e = self.err.borrow_mut();
        if e.is_none() {
            *e = Some(msg.into());
        }
        HVal::Empty
    }
    pub fn take_err(&self) -> Option<String> {
        self.err.borrow_mut().take()
    }
    /// Marks the value as hashed through a structural fallback that is not guaranteed exact.
    pub fn mark_inexact(&self) {
        self.inexact.set(true)
    }
    pub fn take_inexact(&self) -> bool {
        self.inexact.replace(false)
    }
    /// A registry element by network id, written as its key (`Identifier.CODEC`).
    pub fn reg(&self, reg: Reg, id: i32) -> HVal {
        match self.regs.name(reg, id) {
            Some(n) => HVal::Str(Cow::Owned(n.to_owned())),
            None => self.fail(format!("unknown id {id} in registry {}", reg.0)),
        }
    }
    /// An enum constant by network id, written as its serialized name.
    pub fn en(&self, e: En, id: i32) -> HVal {
        match self.regs.enum_name(e, id) {
            Some(n) => HVal::Str(Cow::Owned(n.to_owned())),
            None => self.fail(format!("unknown enum id {id} for {e:?}")),
        }
    }
}

/// A value with a Codec, rendered as the `DynamicOps` calls that Codec makes when encoding.
pub trait Hv {
    fn hv(&self, cx: &HashCx) -> HVal;
}

// ---------------------------------------------------------------- primitives

impl Wire for bool {
    #[inline]
    fn dec(r: &mut Rd, _: Version) -> Res<Self> {
        r.bool()
    }
    #[inline]
    fn enc(&self, w: &mut Wr, _: Version) {
        w.bool(*self)
    }
}
impl Wire for f32 {
    #[inline]
    fn dec(r: &mut Rd, _: Version) -> Res<Self> {
        r.f32()
    }
    #[inline]
    fn enc(&self, w: &mut Wr, _: Version) {
        w.f32(*self)
    }
}
impl Wire for f64 {
    #[inline]
    fn dec(r: &mut Rd, _: Version) -> Res<Self> {
        r.f64()
    }
    #[inline]
    fn enc(&self, w: &mut Wr, _: Version) {
        w.f64(*self)
    }
}
/// `ByteBufCodecs.VAR_INT` (the common case for ints and registry/enum ids). Fixed-width ints use
/// the [`int`] codec module explicitly.
impl Wire for i32 {
    #[inline]
    fn dec(r: &mut Rd, _: Version) -> Res<Self> {
        r.varint()
    }
    #[inline]
    fn enc(&self, w: &mut Wr, _: Version) {
        w.varint(*self)
    }
}
/// `ByteBufCodecs.STRING_UTF8` (also `Identifier.STREAM_CODEC` / `ResourceKey.streamCodec`).
impl Wire for String {
    #[inline]
    fn dec(r: &mut Rd, _: Version) -> Res<Self> {
        r.string()
    }
    #[inline]
    fn enc(&self, w: &mut Wr, _: Version) {
        w.str(self)
    }
}
/// `ByteBufCodecs.optional`
impl<T: Wire> Wire for Option<T> {
    #[inline]
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        if r.bool()? {
            Ok(Some(T::dec(r, v)?))
        } else {
            Ok(None)
        }
    }
    #[inline]
    fn enc(&self, w: &mut Wr, v: Version) {
        match self {
            Some(x) => {
                w.bool(true);
                x.enc(w, v)
            }
            None => w.bool(false),
        }
    }
}
/// Upper bound on speculative pre-allocation from a wire length (elements can be far larger
/// than the bytes that announce them).
const MAX_PREALLOC: usize = 1024;

thread_local! {
    static DEPTH: Cell<u32> = const { Cell::new(0) };
}

/// Nesting limit for self-referential wire types (stacks in containers in stacks, slot displays,
/// hidden effects, ...). Real data nests a handful of levels; without a limit a hostile packet
/// could recurse until the native stack overflows.
pub const MAX_NESTING: u32 = 256;

/// RAII marker for one level of recursive decoding.
pub struct DepthGuard(());

impl DepthGuard {
    #[inline]
    pub fn enter() -> Res<DepthGuard> {
        DEPTH.with(|d| {
            let n = d.get();
            if n >= MAX_NESTING {
                return Err(WireError::Bad("item data nested too deeply"));
            }
            d.set(n + 1);
            Ok(DepthGuard(()))
        })
    }
}
impl Drop for DepthGuard {
    #[inline]
    fn drop(&mut self) {
        DEPTH.with(|d| d.set(d.get().saturating_sub(1)));
    }
}

/// `ByteBufCodecs.list()` / `collection`
impl<T: Wire> Wire for Vec<T> {
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        let n = r.len()?;
        let mut out = Vec::with_capacity(n.min(r.remaining()).min(MAX_PREALLOC));
        for _ in 0..n {
            out.push(T::dec(r, v)?);
        }
        Ok(out)
    }
    fn enc(&self, w: &mut Wr, v: Version) {
        w.varint(self.len() as i32);
        for x in self {
            x.enc(w, v);
        }
    }
}
impl<T: Wire> Wire for Box<T> {
    #[inline]
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        // Every self-referential wire type recurses through a Box (or through a patch / slot
        // display, which guard themselves).
        let _depth = DepthGuard::enter()?;
        Ok(Box::new(T::dec(r, v)?))
    }
    #[inline]
    fn enc(&self, w: &mut Wr, v: Version) {
        (**self).enc(w, v)
    }
}
impl<A: Wire, B: Wire> Wire for (A, B) {
    #[inline]
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        Ok((A::dec(r, v)?, B::dec(r, v)?))
    }
    #[inline]
    fn enc(&self, w: &mut Wr, v: Version) {
        self.0.enc(w, v);
        self.1.enc(w, v);
    }
}
/// `ByteBufCodecs.TAG` / `COMPOUND_TAG` (non-null network NBT).
impl Wire for Tag {
    #[inline]
    fn dec(r: &mut Rd, _: Version) -> Res<Self> {
        r.nbt()
    }
    #[inline]
    fn enc(&self, w: &mut Wr, _: Version) {
        write_nbt(w, self)
    }
}
/// `UUIDUtil.STREAM_CODEC`
impl Wire for u128 {
    #[inline]
    fn dec(r: &mut Rd, _: Version) -> Res<Self> {
        r.uuid()
    }
    #[inline]
    fn enc(&self, w: &mut Wr, _: Version) {
        w.uuid(*self)
    }
}

/// `ByteBufCodecs.INT` (fixed 4 bytes).
pub mod int {
    use super::*;
    #[inline]
    pub fn dec(r: &mut Rd, _: Version) -> Res<i32> {
        r.i32()
    }
    #[inline]
    pub fn enc(x: &i32, w: &mut Wr, _: Version) {
        w.i32(*x)
    }
}
/// `ByteBufCodecs.INT.apply(ByteBufCodecs.list())`
pub mod int_vec {
    use super::*;
    pub fn dec(r: &mut Rd, _: Version) -> Res<Vec<i32>> {
        let n = r.len()?;
        let mut out = Vec::with_capacity(n.min(r.remaining() / 4));
        for _ in 0..n {
            out.push(r.i32()?);
        }
        Ok(out)
    }
    pub fn enc(x: &[i32], w: &mut Wr, _: Version) {
        w.varint(x.len() as i32);
        for i in x {
            w.i32(*i);
        }
    }
}
/// `ByteBufCodecs.INT.apply(ByteBufCodecs::optional)`
pub mod opt_int {
    use super::*;
    pub fn dec(r: &mut Rd, _: Version) -> Res<Option<i32>> {
        r.opt(|r| r.i32())
    }
    pub fn enc(x: &Option<i32>, w: &mut Wr, _: Version) {
        w.opt(x, |w, i| w.i32(*i))
    }
}
/// `ByteBufCodecs.LONG`-less: `BlockPos.STREAM_CODEC`.
pub mod block_pos {
    use super::*;
    use golem::wire::BlockPos;
    pub fn dec(r: &mut Rd, _: Version) -> Res<BlockPos> {
        r.block_pos()
    }
    pub fn enc(x: &BlockPos, w: &mut Wr, _: Version) {
        w.block_pos(*x)
    }
}

/// Defines a record whose `StreamCodec` is `StreamCodec.composite` over its fields in order.
/// `field: T` uses `T: Wire`; `field: T => module` uses `module::{dec, enc}`.
#[macro_export]
macro_rules! wire_struct {
    ($(#[$m:meta])* pub struct $name:ident { $( $(#[$fm:meta])* pub $f:ident : $t:ty $(=> $c:ident)? ),* $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Debug, PartialEq)]
        pub struct $name { $( $(#[$fm])* pub $f: $t ),* }
        impl $crate::net::Wire for $name {
            #[allow(unused_variables)]
            fn dec(r: &mut golem::wire::Rd, v: golem::version::Version) -> golem::wire::Res<Self> {
                Ok($name { $( $f: $crate::wire_struct!(@dec r, v, $t $(, $c)?) ),* })
            }
            #[allow(unused_variables)]
            fn enc(&self, w: &mut golem::wire::Wr, v: golem::version::Version) {
                $( $crate::wire_struct!(@enc w, v, &self.$f, $t $(, $c)?); )*
            }
        }
    };
    (@dec $r:ident, $v:ident, $t:ty) => { <$t as $crate::net::Wire>::dec($r, $v)? };
    (@dec $r:ident, $v:ident, $t:ty, $c:ident) => { $crate::net::$c::dec($r, $v)? };
    (@enc $w:ident, $v:ident, $e:expr, $t:ty) => { $crate::net::Wire::enc($e, $w, $v) };
    (@enc $w:ident, $v:ident, $e:expr, $t:ty, $c:ident) => { $crate::net::$c::enc($e, $w, $v) };
}

// ---------------------------------------------------------------- identifiers

/// `Identifier.toString()` of what `Identifier.parse` makes of a wire string.
pub fn normalize_ident(s: &str) -> Cow<'_, str> {
    match s.find(':') {
        Some(0) => Cow::Owned(format!("minecraft{s}")),
        Some(_) => Cow::Borrowed(s),
        None => Cow::Owned(format!("minecraft:{s}")),
    }
}

/// `Identifier.CODEC` / `ResourceKey.codec` of a wire identifier.
pub fn ident(s: &str) -> HVal {
    HVal::Str(Cow::Owned(normalize_ident(s).into_owned()))
}

pub fn hstr(s: &str) -> HVal {
    HVal::Str(Cow::Owned(s.to_owned()))
}

pub fn hlist<T>(v: &[T], f: impl FnMut(&T) -> HVal) -> HVal {
    HVal::List(v.iter().map(f).collect())
}

/// `ExtraCodecs.compactListCodec`: a single element is written bare.
pub fn compact_list(mut v: Vec<HVal>) -> HVal {
    if v.len() == 1 {
        v.pop().unwrap()
    } else {
        HVal::List(v)
    }
}

/// Entries of a wire map as the Java `Map` it is decoded into holds them: a repeated key keeps
/// its first position and takes the last value.
pub fn dedup_last<K: PartialEq + Clone, V: Clone>(entries: &[(K, V)]) -> Vec<(K, V)> {
    let mut out: Vec<(K, V)> = Vec::with_capacity(entries.len());
    for (k, v) in entries {
        match out.iter_mut().find(|(k2, _)| k2 == k) {
            Some(e) => e.1 = v.clone(),
            None => out.push((k.clone(), v.clone())),
        }
    }
    out
}

/// `UUIDUtil.CODEC`: int array of 4.
pub fn uuid_ints(u: u128) -> HVal {
    HVal::IntArr(vec![(u >> 96) as i32, (u >> 64) as i32, (u >> 32) as i32, u as i32])
}

// ---------------------------------------------------------------- holders

/// `ByteBufCodecs.holder(registry, directCodec)`: a registry reference or an inline value.
#[derive(Clone, Debug, PartialEq)]
pub enum Holder<T> {
    /// Network id in the registry.
    Ref(i32),
    Direct(Box<T>),
}

impl<T: Wire> Wire for Holder<T> {
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        let id = r.varint()?;
        if id == 0 {
            Ok(Holder::Direct(Box::new(T::dec(r, v)?)))
        } else {
            Ok(Holder::Ref(id - 1))
        }
    }
    fn enc(&self, w: &mut Wr, v: Version) {
        match self {
            Holder::Ref(id) => w.varint(id + 1),
            Holder::Direct(x) => {
                w.varint(0);
                x.enc(w, v)
            }
        }
    }
}

impl<T> Holder<T> {
    /// `RegistryFileCodec`: reference -> key, direct -> inline element codec.
    pub fn hv_file(&self, cx: &HashCx, reg: Reg, direct: impl FnOnce(&T) -> HVal) -> HVal {
        match self {
            Holder::Ref(id) => cx.reg(reg, *id),
            Holder::Direct(x) => direct(x),
        }
    }
    /// `RegistryFixedCodec`: direct holders cannot be serialized.
    pub fn hv_fixed(&self, cx: &HashCx, reg: Reg) -> HVal {
        match self {
            Holder::Ref(id) => cx.reg(reg, *id),
            Holder::Direct(_) => cx.fail(format!("Elements from registry {} can't be serialized to a value", reg.0)),
        }
    }
    pub fn id(&self) -> Option<i32> {
        match self {
            Holder::Ref(id) => Some(*id),
            Holder::Direct(_) => None,
        }
    }
}

/// `ByteBufCodecs.holderSet(registry)`: a tag or an explicit id list.
#[derive(Clone, Debug, PartialEq)]
pub enum HolderSet {
    /// Tag id (without `#`).
    Tag(String),
    Ids(Vec<i32>),
}

impl Wire for HolderSet {
    fn dec(r: &mut Rd, _: Version) -> Res<Self> {
        let n = r.varint()? - 1;
        if n == -1 {
            return Ok(HolderSet::Tag(r.string()?));
        }
        if n < 0 {
            return Err(WireError::Bad("negative holder set size"));
        }
        let n = n as usize;
        let mut ids = Vec::with_capacity(n.min(r.remaining()));
        for _ in 0..n {
            ids.push(r.varint()?);
        }
        Ok(HolderSet::Ids(ids))
    }
    fn enc(&self, w: &mut Wr, _: Version) {
        match self {
            HolderSet::Tag(t) => {
                w.varint(0);
                w.str(t)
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

impl HolderSet {
    /// `RegistryCodecs.homogeneousList(registry)` (`HolderSetCodec`, not always-list).
    pub fn hv(&self, cx: &HashCx, reg: Reg) -> HVal {
        match self {
            HolderSet::Tag(t) => HVal::Str(Cow::Owned(format!("#{}", normalize_ident(t)))),
            HolderSet::Ids(ids) => compact_list(ids.iter().map(|i| cx.reg(reg, *i)).collect()),
        }
    }
    pub fn contains_id(&self, id: i32) -> Option<bool> {
        match self {
            HolderSet::Tag(_) => None,
            HolderSet::Ids(ids) => Some(ids.contains(&id)),
        }
    }
}

// ---------------------------------------------------------------- sound events

wire_struct! {
    /// `SoundEvent` (direct form).
    pub struct SoundEvent {
        pub location: String,
        pub fixed_range: Option<f32>,
    }
}

impl Hv for SoundEvent {
    fn hv(&self, _: &HashCx) -> HVal {
        MapB::new().f("sound_id", ident(&self.location)).opt("range", self.fixed_range.map(HVal::Float)).build()
    }
}

/// `Holder<SoundEvent>` (`SoundEvent.STREAM_CODEC` / `SoundEvent.CODEC`).
pub type SoundHolder = Holder<SoundEvent>;

pub fn sound_hv(s: &SoundHolder, cx: &HashCx) -> HVal {
    s.hv_file(cx, Reg::SOUND_EVENT, |d| d.hv(cx))
}

/// Looks up the id of a built-in sound for default comparisons.
pub fn sound_is(s: &SoundHolder, cx: &HashCx, name: &str) -> bool {
    match s {
        Holder::Ref(id) => cx.regs.name(Reg::SOUND_EVENT, *id) == Some(name),
        Holder::Direct(_) => false,
    }
}
