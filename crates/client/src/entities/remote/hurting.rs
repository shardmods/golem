//! Client ticks and box rules of: `AbstractHurtingProjectile` and subclasses: `LargeFireball`, `SmallFireball`, `DragonFireball`, `WitherSkull`, `WindCharge`, `BreezeWindCharge` (`AbstractWindCharge`), and `ShulkerBullet`.
//!
//! Gate: `crates/client/golden/java/egolden/ticks/*Ticks.java` -> `crates/client/data/ticks/<ver>/`,
//! checked by `crates/client/src/entities/golden.rs`.

use super::super::entity::{Entity, H};
use super::super::{Ctx, State};
use golem_math::{Vec3, AABB};
use golem_sim::remote::hurting::{wind_charge_bounding_box, HurtingTraits};
use golem_sim::RemoteTraits;

/// The class's `tick()` when this file ports it; false leaves the entity to the generic tick.
pub(super) fn tick(st: &mut State, cx: &mut Ctx, h: H) -> bool {
    let e = st.store.e(h);
    if e.info.is("ShulkerBullet") {
        st.remote_tick(cx, h, RemoteTraits::SHULKER_BULLET, |b, w, _| {
            b.shulker_bullet_tick(w);
            true
        });
        return true;
    }
    if !e.info.is("AbstractHurtingProjectile") {
        return false;
    }
    let wind = e.info.is("AbstractWindCharge");
    // getInertia(): WitherSkull.isDangerous() ? 0.73F : 0.95F; AbstractWindCharge 1.0F
    let dangerous = e.info.acc("WitherSkull", "DATA_DANGEROUS").map(|a| e.data_bool(a)).unwrap_or(false);
    let inertia: f32 = if wind {
        1.0
    } else if e.info.is("WitherSkull") && dangerous {
        0.73
    } else {
        0.95
    };
    // getLiquidInertia(): 0.8F; AbstractWindCharge returns getInertia()
    let liquid_inertia: f32 = if wind { inertia } else { 0.8 };
    // accelerationPower: 0.1 (field default), 0.0 in the wind charges' constructors
    let traits = HurtingTraits { acceleration_power: if wind { 0.0 } else { 0.1 }, inertia, liquid_inertia, wind_charge: wind };
    // Projectile.owner: the entity the add packet named (by UUID), while it is in the level
    let owner = owner_entity(st, h);
    let owner_root = owner.map(|o| st.root_vehicle(o));
    let left_owner = st.store.e(h).class_state.hurting.left_owner;
    let mut new_left_owner = left_owner;
    st.remote_tick(cx, h, RemoteTraits::HURTING, |b, w, _| {
        // level.getEntities(source, area, canHitEntity), in level order; canHitEntity's owner
        // exception: the owner's root vehicle is not hit before the projectile has left the owner
        let (st, source) = (w.st, w.source);
        let root_of_owner = if left_owner { None } else { owner_root };
        let owner_boxes = |out: &mut Vec<AABB>| match owner_root {
            Some(root) => collect_pickable_boxes(st, root, out),
            None => {}
        };
        new_left_owner = b.hurting_projectile_tick(w, traits, left_owner, owner.map(|_| &owner_boxes as &dyn Fn(&mut Vec<AABB>)), &|area, out| {
            st.store.for_each_in(
                area,
                |_, e| e.bb,
                |hh, e| {
                    if Some(hh) != source && can_hit(st, hh, e, root_of_owner) {
                        out.push(e.bb);
                    }
                    true
                },
            );
        });
        true
    });
    if let Some(e) = st.store.get_mut(h) {
        e.class_state.hurting.left_owner = new_left_owner;
    }
    true
}

/// `Projectile.getOwner()`: the entity with the owner's UUID, when it is in the level and not removed.
fn owner_entity(st: &State, h: H) -> Option<H> {
    let uuid = st.store.e(h).owner?;
    st.store.all().find(|(_, e)| e.uuid == uuid && !e.removed).map(|(oh, _)| oh)
}

/// `owner.getRootVehicle().getSelfAndPassengers().filter(CAN_BE_PICKED)`: the boxes.
fn collect_pickable_boxes(st: &State, h: H, out: &mut Vec<AABB>) {
    let Some(e) = st.store.get(h) else { return };
    if e.is_pickable() {
        out.push(e.bb);
    }
    for &p in &e.passengers {
        collect_pickable_boxes(st, p, out);
    }
}

/// `Entity.canBeHitByProjectile()`, `!noPhysics`, `AbstractWindCharge.canHitEntity` (not a wind
/// charge, not an end crystal), and `Projectile.canHitEntity`'s owner exception: `owner == null ||
/// leftOwner || !owner.isPassengerOfSameVehicle(entity)`. `root_of_owner` is `None` when that
/// exception does not apply (no owner, or the projectile has left it).
fn can_hit(st: &State, h: H, e: &Entity, root_of_owner: Option<H>) -> bool {
    if !(e.is_alive() && e.is_pickable() && !e.no_physics && !e.info.is("ShulkerBullet") && !e.info.is("AbstractWindCharge") && !e.info.is("EndCrystal")) {
        return false;
    }
    match root_of_owner {
        Some(root) => st.root_vehicle(h) != root,
        None => true,
    }
}

/// `getDimensions(pose)` when this file's classes size themselves from their data.
pub(super) fn dimensions(_e: &Entity, _pose: i32) -> Option<golem_sim::player::Dimensions> {
    None
}

/// `makeBoundingBox(position)`: `AbstractWindCharge` (the box starts 0.15 below the position).
pub(super) fn make_bounding_box(e: &Entity, p: Vec3) -> Option<AABB> {
    if !e.info.is("AbstractWindCharge") {
        return None;
    }
    Some(wind_charge_bounding_box(&e.dimensions, p))
}

/// `onSyncedDataUpdated(accessor)` of this file's classes (after the generic handling).
pub(super) fn on_synced_data_updated(_st: &mut State, _cx: &mut Ctx, _h: H, _id: u8) {}

/// Client animation of living classes run after `LivingEntity.tick()` (box changes).
pub(super) fn after_living_tick(_st: &mut State, _cx: &mut Ctx, _h: H) {}

/// Client-side per-entity state this file's classes keep between ticks (fields of the Java
/// entity that are not synched data), stored on every [`Entity`] as `class_state.hurting`.
#[derive(Clone, Debug, Default)]
pub struct ClassState {
    /// `Projectile.leftOwner`: set once the projectile is out of its owner's collision range.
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
