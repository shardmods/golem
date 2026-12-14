//! `HashedStack` / `HashedPatchMap`: what the client sends in container clicks instead of full
//! stacks — the item, the count, a CRC32C hash per added component and the removed types.
//!
//! Known limits of the model (none reachable with data a vanilla server produces):
//! * Codecs validate ranges when encoding too (`ExtraCodecs.NON_NEGATIVE_FLOAT`, `intRange`, ...).
//!   A value outside its range can arrive through the unvalidated stream codec; the real client
//!   then throws when asked to hash it. golem returns a hash for such values instead of an error
//!   (it does report the structural failures: transient components, unknown registry ids,
//!   inline holders of registry-fixed types, undecodable text).
//! * The game caches component encodings keyed by `equals`, and `MobEffectInstance.equals`
//!   ignores hidden effects. Two consume-effect lists differing only in hidden effects therefore
//!   hash, on the real client, to whichever was encoded first in that session; golem always
//!   hashes the value itself.

use crate::component::Component;
use crate::kind_gen::Kind;
use crate::net::{HashCx, Hv};
use crate::reg::Registries;
use crate::stack::ItemStack;
use golem::version::Version;
use golem::wire::{Rd, Res, WireError, Wr};

#[derive(Debug, Clone, PartialEq)]
pub enum HashError {
    /// The real client throws `IllegalArgumentException("Failed to hash ...")` for this value.
    Unencodable(String),
}

impl std::fmt::Display for HashError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HashError::Unencodable(m) => write!(f, "Failed to hash component: {m}"),
        }
    }
}
impl std::error::Error for HashError {}

/// `HashOps.CRC32C` hash of one component value, as the client's `HashGenerator` computes it.
pub fn component_hash(c: &Component, regs: &Registries) -> Result<i32, HashError> {
    let cx = HashCx::new(regs);
    let hv = c.hv(&cx);
    match cx.take_err() {
        Some(e) => Err(HashError::Unencodable(e)),
        None => Ok(hv.hash() as i32),
    }
}

/// Like [`component_hash`], also reporting whether a structural fallback (not guaranteed exact)
/// was involved.
pub fn component_hash_checked(c: &Component, regs: &Registries) -> Result<(i32, bool), HashError> {
    let cx = HashCx::new(regs);
    let hv = c.hv(&cx);
    match cx.take_err() {
        Some(e) => Err(HashError::Unencodable(e)),
        None => Ok((hv.hash() as i32, !cx.take_inexact())),
    }
}

/// `HashedStack`
#[derive(Clone, Debug, PartialEq, Default)]
pub enum HashedStack {
    #[default]
    Empty,
    Actual(HashedItem),
}

/// `HashedStack.ActualItem` with its `HashedPatchMap` flattened in.
#[derive(Clone, Debug, PartialEq)]
pub struct HashedItem {
    pub item: i32,
    pub count: i32,
    /// `(component type, hash)`; a map in the game, so order carries no meaning.
    pub added: Vec<(Kind, i32)>,
    pub removed: Vec<Kind>,
}

impl HashedStack {
    /// `HashedStack.create(stack, hasher)`. The stack's patch is hashed as held by the client,
    /// i.e. after `PatchedDataComponentMap.fromPatch` sanitisation.
    pub fn create(stack: &ItemStack, regs: &Registries) -> Result<HashedStack, HashError> {
        if stack.is_empty() {
            return Ok(HashedStack::Empty);
        }
        let v = regs.version;
        let sanitized;
        let stack = if stack.is_sanitized(v) {
            stack
        } else {
            let mut s = stack.clone();
            s.sanitize(v);
            sanitized = s;
            &sanitized
        };
        let p = stack.patch();
        let mut added = Vec::with_capacity(p.added.len());
        for c in &p.added {
            added.push((c.kind, component_hash(c, regs)?));
        }
        Ok(HashedStack::Actual(HashedItem { item: stack.item, count: stack.count, added, removed: p.removed.clone() }))
    }

    /// `HashedStack.matches(stack, hasher)`: the rule the server applies to decide whether the
    /// client's view of a slot is up to date.
    pub fn matches(&self, stack: &ItemStack, regs: &Registries) -> bool {
        match self {
            HashedStack::Empty => stack.is_empty(),
            HashedStack::Actual(h) => {
                if h.count != stack.count || h.item != stack.item_or_air() {
                    return false;
                }
                let p = stack.patch();
                if p.removed.len() != h.removed.len() || !p.removed.iter().all(|k| h.removed.contains(k)) {
                    return false;
                }
                if h.added.len() != p.added.len() {
                    return false;
                }
                p.added.iter().all(|c| match h.added.iter().find(|(k, _)| *k == c.kind) {
                    Some((_, expected)) => component_hash(c, regs) == Ok(*expected),
                    None => false,
                })
            }
        }
    }

    /// `HashedStack.STREAM_CODEC`
    pub fn decode(r: &mut Rd, v: Version) -> Res<HashedStack> {
        if !r.bool()? {
            return Ok(HashedStack::Empty);
        }
        let item = r.varint()?;
        let count = r.varint()?;
        let kind = |r: &mut Rd| -> Res<Kind> {
            let id = r.varint()?;
            Kind::from_id(v, id).ok_or_else(|| WireError::BadOwned(format!("unknown data component type id {id}")))
        };
        let n = r.len()?;
        if n > 256 {
            return Err(WireError::TooLong { len: n, max: 256 });
        }
        let mut added = Vec::with_capacity(n);
        for _ in 0..n {
            added.push((kind(r)?, r.i32()?));
        }
        let n = r.len()?;
        if n > 256 {
            return Err(WireError::TooLong { len: n, max: 256 });
        }
        let mut removed = Vec::with_capacity(n);
        for _ in 0..n {
            removed.push(kind(r)?);
        }
        Ok(HashedStack::Actual(HashedItem { item, count, added, removed }))
    }

    /// Entries are written in the stack's patch order. The game iterates an `IdentityHashMap`
    /// here, so its order is arbitrary and no particular order is "the" client's.
    pub fn encode(&self, w: &mut Wr, v: Version) {
        match self {
            HashedStack::Empty => w.bool(false),
            HashedStack::Actual(h) => {
                w.bool(true);
                w.varint(h.item);
                w.varint(h.count);
                w.varint(h.added.len() as i32);
                for (k, hash) in &h.added {
                    w.varint(k.id(v).unwrap_or(-1));
                    w.i32(*hash);
                }
                w.varint(h.removed.len() as i32);
                for k in &h.removed {
                    w.varint(k.id(v).unwrap_or(-1));
                }
            }
        }
    }

    /// Same value with entries sorted by network id (a canonical form for comparisons).
    pub fn sorted(mut self, v: Version) -> HashedStack {
        if let HashedStack::Actual(h) = &mut self {
            h.added.sort_by_key(|(k, _)| k.id(v));
            h.removed.sort_by_key(|k| k.id(v));
        }
        self
    }
}
