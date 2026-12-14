//! golem-menu: the vanilla client's inventory / container prediction for 26.1.2, 26.2 and 26.3.
//!
//! When a player clicks in a container the client simulates the click locally and tells the
//! server what it *predicts* (`ServerboundContainerClickPacket`: changed slots and carried item
//! as hashed stacks). This crate is a literal port of that simulation for every menu type, plus
//! the packet handlers and the screen-level input logic around it. It is verified step by step
//! against the real game (`golden/`, `tests/golden.rs`).

pub mod bundle;
pub mod client;
pub mod combine;
pub mod creative_tabs;
pub mod env;
pub mod ext;
pub mod font;
pub mod inventory;
pub mod lang;
mod kinds;
pub mod layout;
pub mod menu;
pub mod merchant;
pub mod screen;
pub mod search;

pub use client::{ClickPacket, Containers};
pub use env::Env;
pub use inventory::{Effect, EquipmentSlot, Inventory, Player};
pub use menu::{ClickType, Menu, MenuError, MenuKind, MountInfo, Slot, SlotKind, SLOT_CLICKED_OUTSIDE};
pub use merchant::{ItemCost, MerchantOffer};
