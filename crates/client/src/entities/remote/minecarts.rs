//! Client ticks and box rules of: `AbstractMinecart` and subclasses (`Minecart`, chest / furnace / hopper / TNT / spawner / command block minecarts) while no local player controls them.
//!
//! Gate: `crates/client/golden/java/egolden/ticks/*Ticks.java` -> `crates/client/data/ticks/<ver>/`,
//! checked by `crates/client/src/entities/golden.rs`.
//!
//! The client has no motion of its own for these classes (`OldMinecartBehavior.tick()` only
//! interpolates or re-applies the position on the client; the rails, gravity and pushing are
//! server side). `MINECART_IMPROVEMENTS` (`NewMinecartBehavior`) is a datapack feature that is off
//! by default; this file ports the `OldMinecartBehavior` client path only.

use super::super::entity::{Entity, H};
use super::super::{Ctx, State};
use golem_math::Vec3;
use golem_proto::cb::entity_data::EntityData;

/// The state of `OldMinecartBehavior` that is not synched data, stored on every [`Entity`] as
/// `class_state.minecarts`.
#[derive(Clone, Debug)]
pub struct ClassState {
    /// `targetDeltaMovement`: set by `lerpMotion`, restored by `onInterpolation` when an
    /// interpolation starts.
    pub target_delta_movement: Vec3,
}

impl Default for ClassState {
    fn default() -> Self {
        ClassState { target_delta_movement: Vec3::ZERO }
    }
}

/// `OldMinecartBehavior.lerpMotion(movement)`: `targetDeltaMovement = movement;
/// setDeltaMovement(targetDeltaMovement)`. The same on 26.1.2, 26.2 and 26.3.
pub(super) fn lerp_motion(e: &mut Entity, movement: Vec3) -> bool {
    if !e.info.is("AbstractMinecart") {
        return false;
    }
    e.class_state.minecarts.target_delta_movement = movement;
    e.delta_movement = movement;
    true
}

/// `OldMinecartBehavior.onInterpolationStart(handler)` (26.2: the handler's `onInterpolation`
/// callback): `setDeltaMovement(targetDeltaMovement)` when a position packet starts an interpolation.
pub(super) fn on_interpolation_start(e: &mut Entity) {
    if e.info.is("AbstractMinecart") {
        e.delta_movement = e.class_state.minecarts.target_delta_movement;
    }
}

/// `AbstractMinecart.tick()` on the client; the classes are not living, so the generic
/// `tick_entity` hands them here before its own match.
pub(super) fn tick(st: &mut State, cx: &mut Ctx, h: H) -> bool {
    if !st.store.e(h).info.is("AbstractMinecart") {
        return false;
    }
    st.abstract_minecart_tick(cx, h);
    true
}

/// `getDimensions(pose)` when this file's classes size themselves from their data.
pub(super) fn dimensions(_e: &Entity, _pose: i32) -> Option<golem_sim::player::Dimensions> {
    None
}

/// `makeBoundingBox(position)` overrides.
pub(super) fn make_bounding_box(_e: &Entity, _p: golem_math::Vec3) -> Option<golem_math::AABB> {
    None
}

/// `onSyncedDataUpdated(accessor)` of this file's classes (after the generic handling).
pub(super) fn on_synced_data_updated(_st: &mut State, _cx: &mut Ctx, _h: H, _id: u8) {}

/// Client animation of living classes run after `LivingEntity.tick()` (box changes).
pub(super) fn after_living_tick(_st: &mut State, _cx: &mut Ctx, _h: H) {}

impl State {
    /// `AbstractMinecart.tick()` on the client:
    /// `hurtTime--` and `damage--` (synched data, while positive); `checkBelowWorld()`; `computeSpeed()`
    /// and `handlePortal()` (not observable on the client); `behavior.tick()` (client branch of
    /// `OldMinecartBehavior`); `updateFluidInteraction()`, the lava branch and `firstTick = false`.
    fn abstract_minecart_tick(&mut self, cx: &mut Ctx, h: H) {
        // VehicleEntity.DATA_ID_HURT (int) and DATA_ID_DAMAGE (float): both default to 0
        if let Some(acc) = self.store.e(h).info.acc("VehicleEntity", "DATA_ID_HURT") {
            let hurt = match self.store.e(h).data(acc) {
                Some(EntityData::Int(v)) => *v,
                _ => 0,
            };
            if hurt > 0 {
                if let Some(e) = self.store.get_mut(h) {
                    e.set_data(acc, EntityData::Int(hurt - 1));
                }
            }
        }
        if let Some(acc) = self.store.e(h).info.acc("VehicleEntity", "DATA_ID_DAMAGE") {
            let damage = match self.store.e(h).data(acc) {
                Some(EntityData::Float(v)) => *v,
                _ => 0.0,
            };
            if damage > 0.0 {
                if let Some(e) = self.store.get_mut(h) {
                    e.set_data(acc, EntityData::Float(damage - 1.0));
                }
            }
        }
        // checkBelowWorld(): onBelowWorld() discards the entity
        if self.store.e(h).position.y < (cx.level.min_y - 64) as f64 {
            self.remove_entity(cx, h);
            return;
        }
        // behavior.tick(), client side: an active interpolation moves the entity (26.2 here; 26.3
        // runs it in commonTick before tick()); otherwise reapplyPosition() and the rotations
        // wrapped to [0, 360)
        if self.store.e(h).is_interpolating() {
            self.interpolate_in_tick(cx, h);
        } else {
            let p = self.store.e(h).position;
            self.set_pos(cx, h, p);
            let e = self.store.e_mut(h);
            e.x_rot %= 360.0;
            e.y_rot %= 360.0;
        }
        if self.store.get(h).is_none() {
            return;
        }
        // updateFluidInteraction(), isInLava() and firstTick = false, on the entity's body
        self.remote_tick(cx, h, golem_sim::RemoteTraits::MINECART, |b, w, _| {
            b.minecart_tick_tail(w);
            true
        });
    }
}

/// `setPos(x, y, z)` overrides: true when handled (the generic one moves the entity and its box).
pub(super) fn set_pos(_st: &mut State, _cx: &mut Ctx, _h: H, _p: golem_math::Vec3) -> bool {
    false
}
