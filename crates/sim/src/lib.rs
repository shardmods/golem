//! The vanilla client's player movement simulation (Minecraft 26.1.2 / 26.2 / 26.3),
//! ported literally: no rendering, no networking.
//!
//! * [`world`] — the [`World`] trait the sim queries, per-state [`BlockProps`], and an
//!   in-memory [`TestWorld`].
//! * [`player`] — [`LocalPlayer`]: `Entity` / `LivingEntity` / `Player` / `LocalPlayer`.
//! * [`input`] — key state → `Input`, mouse turning.
//! * [`output`] — [`Out`]: packets the sim wants sent, in `connection.send` order.
//! * [`attributes`] — the attribute map with vanilla's modifier iteration order.
//!
//! Per game tick the integration layer applies inbound packets through the
//! `handle_*` methods, calls [`LocalPlayer::turn`] for mouse movement, sets
//! [`LocalPlayer::keys`], calls [`LocalPlayer::tick_non_passenger`] and drains
//! [`LocalPlayer::out`].

pub mod attributes;
pub mod clip;
pub mod collision;
pub mod remote;
pub mod fluid;
pub mod input;
pub mod output;
pub mod player;
pub mod vehicle;
pub mod world;

pub use attributes::{Attribute, Modifier, ModifierId, Operation};
pub use golem_math::java::JvmMath;
pub use golem_math::Ver;
pub use input::Input;
pub use output::{Out, PlayerCommand};
pub use player::{Abilities, Body, BubbleRule, Effect, GameMode, LocalPlayer, Options, Pose, Relative, RemoteTraits, Snapshot, TeleportChange, UseEffects, VehicleState};
pub use world::{BlockKind, BlockProps, FluidKind, FluidState, ShapeOffset, StateId, TestWorld, World, WorldBorder};
