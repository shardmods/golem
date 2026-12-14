//! Non-living entities every client ticks itself between the server's position updates
//! (falling blocks, items, projectiles, ...): where they are decides what the crosshair picks and
//! what collides with or pushes the local player, so their client tick is ported literally.
//!
//! The body is a [`LocalPlayer`] with [`Body::Remote`]: `Entity.baseTick`, `Entity.move`,
//! collisions and `applyEffectsFromBlocks` are the same code as for every entity, with the overrides
//! of a non-living entity the client is not authoritative for (`isLocalInstanceAuthoritative()`
//! false: no `checkFallDamage`, and the vertical collision only updates when it moved vertically;
//! up to 26.2 `canSimulateMovement()` false: no restitution / fall-on bounce on the client; 26.3
//! `MoveSimulationType.SERVER_AND_CLIENT` classes run restitution) and the class's
//! [`RemoteTraits`]. Each class's `tick()` is a method here, gated by an entity tick golden
//! (`crates/client/golden/java/egolden/ticks/<Class>Ticks.java`, `crates/client/src/entities/golden.rs`).

pub mod arrows;
pub mod throwables;
pub mod hurting;
pub mod misc;
pub mod minecarts;

use golem_math::{Vec3, Ver};

use crate::player::{Body, LocalPlayer, MoverType, RemoteTraits};
use crate::world::{FluidKind, StateId, World};

impl RemoteTraits {
    /// `FallingBlockEntity`
    pub const FALLING_BLOCK: RemoteTraits =
        RemoteTraits { gravity: 0.04, air_drag: 0.98, server_and_client: true, falling_block: true, pushed_by_fluid: true, bubble: crate::player::BubbleRule::Entity };
    /// `PrimedTnt`
    pub const PRIMED_TNT: RemoteTraits =
        RemoteTraits { gravity: 0.04, air_drag: 0.98, server_and_client: true, falling_block: false, pushed_by_fluid: true, bubble: crate::player::BubbleRule::Entity };
    /// `ItemEntity`
    pub const ITEM: RemoteTraits = RemoteTraits { gravity: 0.04, air_drag: 0.98, server_and_client: true, falling_block: false, pushed_by_fluid: true, bubble: crate::player::BubbleRule::Entity };
}

impl LocalPlayer {
    /// A [`Body::Remote`] body of the given class traits.
    pub fn new_remote_body(ver: golem_math::Ver, dimensions: crate::player::Dimensions, traits: RemoteTraits) -> LocalPlayer {
        let mut b = LocalPlayer::new_body(ver, Body::Remote, dimensions);
        b.remote = traits;
        b
    }

    /// The client side of `FallingBlockEntity.tick()` (it does not call `super.tick()`, so no
    /// `baseTick`). `block_state` is `Block.stateById(packet.getData())` from the spawn packet.
    /// Returns false when the entity discards itself (an air block state).
    pub fn falling_block_tick<W: World>(&mut self, w: &W, block_state: StateId) -> bool {
        debug_assert!(self.body == Body::Remote);
        if w.props(block_state).is_air() {
            // discard()
            return false;
        }
        // time++ (server only reads it)
        // applyGravity()
        let gravity = self.get_gravity();
        if gravity != 0.0 {
            self.set_delta_movement(self.delta_movement.add(0.0, -gravity, 0.0));
        }
        // move(MoverType.SELF, getDeltaMovement())
        let delta = self.get_delta_movement();
        self.entity_move(w, MoverType::SelfMove, delta);
        // applyEffectsFromBlocks(); handlePortal() (server only); the landing branch is
        // `level() instanceof ServerLevel` only
        self.apply_effects_from_blocks(w);
        // 26.1: scale(0.98); 26.2+: scale(getAirDrag()) = (double)0.98F
        let drag = if self.ver == Ver::V26_1 { 0.98 } else { self.get_air_drag() as f64 };
        let m = self.get_delta_movement();
        self.set_delta_movement(Vec3::new(m.x * drag, m.y * drag, m.z * drag));
        true
    }

    /// `Entity.applyGravity()`
    pub(crate) fn apply_gravity(&mut self) {
        let gravity = self.get_gravity();
        if gravity != 0.0 {
            self.set_delta_movement(self.delta_movement.add(0.0, -gravity, 0.0));
        }
    }

    /// `ItemEntity.tick()` on the client. `empty`: `getItem().isEmpty()`; `id`: the entity id
    /// (`(tickCount + getId()) % 4` spreads the resting items' block checks). The caller has run
    /// `ClientLevel.tickNonPassenger`'s `setOldPosAndRot(); tickCount++` and `baseTick`'s
    /// `checkBelowWorld`. Returns false when the entity discards itself.
    pub fn item_entity_tick<W: World>(&mut self, w: &W, empty: bool, id: i32) -> bool {
        debug_assert!(self.body == Body::Remote);
        if empty {
            // discard()
            return false;
        }
        // super.tick() -> Entity.baseTick()
        self.entity_base_tick(w);
        // pickupDelay: server state
        self.xo = self.position.x;
        self.yo = self.position.y;
        self.zo = self.position.z;
        if self.is_in_water() && self.get_fluid_height(FluidKind::Water) > 0.1f32 as f64 {
            // setUnderwaterMovement(): setFluidMovement(0.99F)
            self.set_fluid_movement(0.99f32 as f64);
        } else if self.is_in_lava() && self.get_fluid_height(FluidKind::Lava) > 0.1f32 as f64 {
            // setUnderLavaMovement(): setFluidMovement(0.95F)
            self.set_fluid_movement(0.95f32 as f64);
        } else {
            self.apply_gravity();
        }
        // level().isClientSide(): noPhysics = false
        self.no_physics = false;
        if self.on_ground && !(self.delta_movement.horizontal_distance_sqr() > 1.0E-5f32 as f64) && self.tick_count.wrapping_add(id) % 4 != 0 {
            self.apply_effects_from_blocks_for_last_movements(w);
        } else {
            let delta = self.get_delta_movement();
            self.entity_move(w, MoverType::SelfMove, delta);
            self.apply_effects_from_blocks(w);
            // getBlockState(getBlockPosBelowThatAffectsMyMovement()).getBlock().getFriction()
            let below_friction = w.props(w.block_state(self.get_block_pos_below_that_affects_my_movement(w))).friction;
            let below = || below_friction;
            let m = self.get_delta_movement();
            if self.ver == Ver::V26_1 {
                // friction = onGround ? blockFriction * 0.98F : 0.98F; multiply(friction, 0.98, friction)
                let friction = if self.on_ground { below() * 0.98f32 } else { 0.98f32 };
                self.set_delta_movement(m.multiply(friction as f64, 0.98, friction as f64));
            } else {
                // groundFriction = airDrag (* blockFriction on the ground); multiply(groundFriction, airDrag, groundFriction)
                let air_drag = self.get_air_drag();
                let mut ground_friction = air_drag;
                if self.on_ground {
                    ground_friction *= below();
                }
                self.set_delta_movement(m.multiply(ground_friction as f64, air_drag as f64, ground_friction as f64));
            }
            if self.on_ground {
                let m = self.get_delta_movement();
                if m.y < 0.0 {
                    self.set_delta_movement(m.multiply(1.0, -0.5, 1.0));
                }
            }
        }
        // mergeWithNeighbours, age, despawn: server side
        // needsSync |= updateFluidInteraction()
        self.update_fluid_interaction(w);
        true
    }

    /// `PrimedTnt.tick()` on the client; `fuse` is `getFuse()` before the tick. Returns the fuse
    /// after it (`setFuse(fuse - 1)`); at 0 or below the entity discards itself.
    pub fn primed_tnt_tick<W: World>(&mut self, w: &W, fuse: i32) -> i32 {
        debug_assert!(self.body == Body::Remote);
        // handlePortal(): server side
        self.apply_gravity();
        let delta = self.get_delta_movement();
        self.entity_move(w, MoverType::SelfMove, delta);
        self.apply_effects_from_blocks(w);
        // 26.1: scale(0.98); 26.2+: scale(getAirDrag())
        let drag = if self.ver == Ver::V26_1 { 0.98 } else { self.get_air_drag() as f64 };
        let m = self.get_delta_movement();
        self.set_delta_movement(Vec3::new(m.x * drag, m.y * drag, m.z * drag));
        if self.on_ground {
            self.set_delta_movement(self.get_delta_movement().multiply(0.7, -0.5, 0.7));
        }
        let fuse = fuse.wrapping_sub(1);
        if fuse > 0 {
            self.update_fluid_interaction(w);
        }
        fuse
    }

    /// `ItemEntity.setFluidMovement(multiplier)`
    fn set_fluid_movement(&mut self, multiplier: f64) {
        let m = self.get_delta_movement();
        let up = if m.y < 0.06f32 as f64 { 5.0E-4f32 } else { 0.0f32 };
        self.set_delta_movement(Vec3::new(m.x * multiplier, m.y + up as f64, m.z * multiplier));
    }
}
