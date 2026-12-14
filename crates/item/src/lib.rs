//! golem-item: item stacks, data components and their hashing, as the 26.x network sees them.
//!
//! * [`ItemStack`] / [`Patch`] / [`Component`]: `ItemStack.OPTIONAL_STREAM_CODEC`, the
//!   "untrusted" (length-prefixed) serverbound variant, `DataComponentPatch.STREAM_CODEC` and the
//!   typed network codec of every data component type, decode and encode, byte-exact.
//! * [`HashedStack`]: what container clicks carry instead of stacks. Built by encoding each
//!   component through its *Codec* into a port of `HashOps` (CRC32C) — see [`hash`].
//! * Stack semantics for client-side prediction (defaults per item, count/damage rules,
//!   same-item-same-components, ...).
//! * Adjacent network types: slot/recipe displays, ingredients, particles, number formats.
//!
//! Every format here was read from the 26.1.2 / 26.2 / 26.3 sources and is verified against
//! golden data produced by the real game (`golden/`, `tests/golden.rs`).

pub mod chat;
pub mod component;
pub mod defaults;
pub mod display;
pub mod eq;
pub mod hash;
pub mod hashed;
mod kind_gen;
pub mod nbtcodec;
pub mod net;
pub mod particle;
mod particle_gen;
pub mod profile;
pub mod reg;
pub mod snbt;
pub mod stack;
pub mod text;
pub mod trade;
pub mod types;

pub use component::{Component, Value};
pub use hash::HVal;
pub use hashed::{component_hash, HashError, HashedItem, HashedStack};
pub use kind_gen::*;
pub use net::{HashCx, Holder, HolderSet, Hv, Wire};
pub use reg::{En, Reg, Registries};
pub use stack::{ItemStack, ItemStackTemplate, Patch};
pub use text::Text;
