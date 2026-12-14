//! Client-side behaviour of entity classes, one file per batch of related classes (see
//! `crates/client/ENTITY_COVERAGE.md`): the client tick of entities the client moves itself
//! between server updates (projectiles, items, minecarts, ...) and the box rules of classes
//! whose size or shape comes from their data or a client animation. Each file is gated by entity
//! tick goldens (`crates/client/golden/java/egolden/ticks/`, `crates/client/src/entities/golden.rs`).
//!
//! The shared entity code calls the hooks below; each batch file answers for its own classes
//! only (by `entity.info.is("Class")`) and returns `false` / `None` otherwise.

use super::entity::{Entity, H};
use super::{Ctx, State};

mod arrows;
mod throwables;
mod hurting;
mod misc;
mod minecarts;
mod shapes;

/// The class's client `tick()`: true when a batch handled it.
pub(super) fn tick(st: &mut State, cx: &mut Ctx, h: H) -> bool {
    if arrows::tick(st, cx, h) {
        return true;
    }
    if throwables::tick(st, cx, h) {
        return true;
    }
    if hurting::tick(st, cx, h) {
        return true;
    }
    if misc::tick(st, cx, h) {
        return true;
    }
    if minecarts::tick(st, cx, h) {
        return true;
    }
    if shapes::tick(st, cx, h) {
        return true;
    }
    false
}

/// `getDimensions(pose)` overrides.
pub(super) fn dimensions(e: &Entity, pose: i32) -> Option<golem_sim::player::Dimensions> {
    None.or_else(|| arrows::dimensions(e, pose)).or_else(|| throwables::dimensions(e, pose)).or_else(|| hurting::dimensions(e, pose)).or_else(|| misc::dimensions(e, pose)).or_else(|| minecarts::dimensions(e, pose)).or_else(|| shapes::dimensions(e, pose))
}

/// `makeBoundingBox(position)` overrides.
pub(super) fn make_bounding_box(e: &Entity, p: golem_math::Vec3) -> Option<golem_math::AABB> {
    None.or_else(|| arrows::make_bounding_box(e, p)).or_else(|| throwables::make_bounding_box(e, p)).or_else(|| hurting::make_bounding_box(e, p)).or_else(|| misc::make_bounding_box(e, p)).or_else(|| minecarts::make_bounding_box(e, p)).or_else(|| shapes::make_bounding_box(e, p))
}

/// Class-specific `onSyncedDataUpdated(accessor)`.
pub(super) fn on_synced_data_updated(st: &mut State, cx: &mut Ctx, h: H, id: u8) {
    if st.store.get(h).is_some() {
        arrows::on_synced_data_updated(st, cx, h, id);
    }
    if st.store.get(h).is_some() {
        throwables::on_synced_data_updated(st, cx, h, id);
    }
    if st.store.get(h).is_some() {
        hurting::on_synced_data_updated(st, cx, h, id);
    }
    if st.store.get(h).is_some() {
        misc::on_synced_data_updated(st, cx, h, id);
    }
    if st.store.get(h).is_some() {
        minecarts::on_synced_data_updated(st, cx, h, id);
    }
    if st.store.get(h).is_some() {
        shapes::on_synced_data_updated(st, cx, h, id);
    }
}

/// Client animation of living classes after `LivingEntity.tick()`.
pub(super) fn after_living_tick(st: &mut State, cx: &mut Ctx, h: H) {
    if st.store.get(h).is_some() {
        arrows::after_living_tick(st, cx, h);
    }
    if st.store.get(h).is_some() {
        throwables::after_living_tick(st, cx, h);
    }
    if st.store.get(h).is_some() {
        hurting::after_living_tick(st, cx, h);
    }
    if st.store.get(h).is_some() {
        misc::after_living_tick(st, cx, h);
    }
    if st.store.get(h).is_some() {
        minecarts::after_living_tick(st, cx, h);
    }
    if st.store.get(h).is_some() {
        shapes::after_living_tick(st, cx, h);
    }
}

/// The per-batch client-side state of one entity (see each batch's `ClassState`).
#[derive(Clone, Debug, Default)]
pub struct ClassStates {
    pub arrows: arrows::ClassState,
    pub throwables: throwables::ClassState,
    pub hurting: hurting::ClassState,
    pub misc: misc::ClassState,
    pub minecarts: minecarts::ClassState,
    pub shapes: shapes::ClassState,
}

/// `lerpMotion(movement)` overrides: true when a batch handled it.
pub(super) fn lerp_motion(e: &mut Entity, movement: golem_math::Vec3) -> bool {
    if arrows::lerp_motion(e, movement) {
        return true;
    }
    if throwables::lerp_motion(e, movement) {
        return true;
    }
    if hurting::lerp_motion(e, movement) {
        return true;
    }
    if misc::lerp_motion(e, movement) {
        return true;
    }
    if minecarts::lerp_motion(e, movement) {
        return true;
    }
    if shapes::lerp_motion(e, movement) {
        return true;
    }
    false
}

/// `onInterpolationStart`: a position packet started a new interpolation.
pub(super) fn on_interpolation_start(e: &mut Entity) {
    arrows::on_interpolation_start(e);
    throwables::on_interpolation_start(e);
    hurting::on_interpolation_start(e);
    misc::on_interpolation_start(e);
    minecarts::on_interpolation_start(e);
    shapes::on_interpolation_start(e);
}

/// Class-specific `recreateFromPacket` steps after the generic spawn: `AbstractMinecart`
/// hands the spawn motion to its behaviour (`behavior.lerpMotion(getDeltaMovement())`).
pub(super) fn recreate_from_packet(e: &mut Entity) {
    if e.info.is("AbstractMinecart") {
        let d = e.delta_movement;
        e.lerp_motion(d);
    }
}

/// `setPos(x, y, z)` overrides: true when a batch handled it.
pub(super) fn set_pos(st: &mut State, cx: &mut Ctx, h: H, p: golem_math::Vec3) -> bool {
    if arrows::set_pos(st, cx, h, p) {
        return true;
    }
    if throwables::set_pos(st, cx, h, p) {
        return true;
    }
    if hurting::set_pos(st, cx, h, p) {
        return true;
    }
    if misc::set_pos(st, cx, h, p) {
        return true;
    }
    if minecarts::set_pos(st, cx, h, p) {
        return true;
    }
    if shapes::set_pos(st, cx, h, p) {
        return true;
    }
    false
}
