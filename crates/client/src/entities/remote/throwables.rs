//! Client ticks and box rules of: `ThrowableProjectile` and subclasses: `Snowball`, `ThrownEgg`, `ThrownEnderpearl`, `ThrownExperienceBottle`, `ThrownSplashPotion` / `ThrownLingeringPotion` (`AbstractThrownPotion`), and `LlamaSpit`.
//!
//! Gate: `crates/client/golden/java/egolden/ticks/*Ticks.java` -> `crates/client/data/ticks/<ver>/`,
//! checked by `crates/client/src/entities/golden.rs`.

use super::super::entity::{Entity, H};
use super::super::world::EntityWorld;
use super::super::{Ctx, State};
use golem_math::AABB;
use golem_sim::remote::throwables::ProjectileWorld;
use golem_sim::RemoteTraits;

/// The owner of the projectile `h` (`Projectile.getOwner()`: the entity with the owner's UUID,
/// while it is in the level).
fn owner_of(st: &State, h: H) -> Option<H> {
    let uuid = st.store.get(h)?.owner?;
    st.store.all().find(|(_, e)| e.uuid == uuid).map(|(o, _)| o)
}

/// The entity side of a projectile's hit detection (`Level.getEntities(source, area, canHitEntity)`,
/// see `golem_sim::remote::throwables`): entities alive and pickable (`Entity.canBeHitByProjectile`),
/// not spectators, whose box intersects the area, and while the projectile has not left its owner
/// behind, not riding the owner's vehicle group (`!owner.isPassengerOfSameVehicle(entity)`).
/// The local player is one of them (its box mirrors the body).
impl ProjectileWorld for EntityWorld<'_> {
    fn projectile_target_boxes(&self, area: &AABB, left_owner: bool, out: &mut Vec<AABB>) {
        let owner = self.source.and_then(|s| owner_of(self.st, s));
        let owner_root = owner.map(|o| self.st.root_vehicle(o));
        self.st.store.for_each_in(area, |_, e| e.bb, |h, e| {
            if Some(h) != self.source && e.bb.intersects(area) && e.is_alive() && e.is_pickable() && !self.st.is_spectator(e, None) {
                let same_vehicle = owner_root == Some(self.st.root_vehicle(h));
                if left_owner || !same_vehicle {
                    out.push(e.bb);
                }
            }
            true
        });
    }

    /// `Projectile.isOutsideOwnerCollisionRange`: `owner.getRootVehicle().getSelfAndPassengers()`
    /// filtered by `CAN_BE_PICKED` has no box intersecting `aabb`.
    fn owner_outside_range(&self, aabb: &AABB) -> bool {
        let Some(owner) = self.source.and_then(|s| owner_of(self.st, s)) else { return true };
        let root = self.st.root_vehicle(owner);
        let mut stack = vec![root];
        while let Some(h) = stack.pop() {
            let Some(e) = self.st.store.get(h) else { continue };
            if e.is_pickable() && !self.st.is_spectator(e, None) && e.bb.intersects(aabb) {
                return false;
            }
            stack.extend(e.passengers.iter().copied());
        }
        true
    }
}

/// The class's `tick()` when this file ports it; false leaves the entity to the generic tick.
pub(super) fn tick(st: &mut State, cx: &mut Ctx, h: H) -> bool {
    let e: &Entity = st.store.e(h);
    let traits = if e.info.is("LlamaSpit") {
        RemoteTraits::LLAMA_SPIT
    } else if e.info.is("ThrownEnderpearl") {
        RemoteTraits::ENDER_PEARL
    } else if e.info.is("ThrownExperienceBottle") {
        RemoteTraits::EXPERIENCE_BOTTLE
    } else if e.info.is("AbstractThrownPotion") {
        RemoteTraits::POTION
    } else if e.info.is("ThrowableProjectile") {
        RemoteTraits::THROWABLE
    } else {
        return false;
    };
    // Projectile.leftOwner: kept between ticks (class state), read by the hit test of this tick
    let mut left_owner = e.class_state.throwables.left_owner;
    if e.info.is("LlamaSpit") {
        st.remote_tick(cx, h, traits, |b, w, _| b.llama_spit_tick(w, &mut left_owner));
    } else {
        st.remote_tick(cx, h, traits, |b, w, _| {
            b.throwable_tick(w, &mut left_owner);
            true
        });
    }
    if let Some(e) = st.store.get_mut(h) {
        e.class_state.throwables.left_owner = left_owner;
    }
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

/// Client-side per-entity state this file's classes keep between ticks (fields of the Java
/// entity that are not synched data), stored on every [`Entity`] as `class_state.throwables`.
#[derive(Clone, Debug, Default)]
pub struct ClassState {
    /// `Projectile.leftOwner`
    pub left_owner: bool,
}

/// `lerpMotion(movement)` overrides: true when handled (the generic one sets the delta).
pub(super) fn lerp_motion(_e: &mut Entity, _movement: golem_math::Vec3) -> bool {
    false
}

/// `onInterpolationStart(handler)` (26.3 `Entity.onInterpolationStart`; 26.2 the handler's
/// `onInterpolationStart` callback): runs when a position packet starts a new interpolation.
pub(super) fn on_interpolation_start(_e: &mut Entity) {}

/// `setPos(x, y, z)` overrides: true when handled (the generic one moves the entity and its box).
pub(super) fn set_pos(_st: &mut State, _cx: &mut Ctx, _h: H, _p: golem_math::Vec3) -> bool {
    false
}
