//! Client ticks and box rules of: `AbstractArrow` and subclasses: `Arrow`, `SpectralArrow`, `ThrownTrident` (flight, sticking in blocks, `inGround`, shaking, trident return).
//!
//! Gate: `crates/client/golden/java/egolden/ticks/*Ticks.java` -> `crates/client/data/ticks/<ver>/`,
//! checked by `crates/client/src/entities/golden.rs`.

use super::super::entity::{Entity, H};
use super::super::kinds::Kind;
use super::super::{Ctx, State};
use golem_math::Vec3;
use golem_proto::cb::entity_data::EntityData;
use golem_sim::remote::arrows::{ArrowState, OwnerState, TridentReturn, ARROW_WATER_INERTIA, TRIDENT_WATER_INERTIA};

/// `AbstractArrow.tick()` (and `ThrownTrident.tick()`'s loyalty return) on the client.
pub(super) fn tick(st: &mut State, cx: &mut Ctx, h: H) -> bool {
    let e = st.store.e(h);
    if !e.info.is("AbstractArrow") {
        return false;
    }
    let trident = e.info.is("ThrownTrident");
    let (Some(acc_in_ground), Some(acc_flags), Some(acc_pierce)) = (
        e.info.acc("AbstractArrow", "IN_GROUND"),
        e.info.acc("AbstractArrow", "ID_FLAGS"),
        e.info.acc("AbstractArrow", "PIERCE_LEVEL"),
    ) else {
        return false;
    };
    let flags = e.data_byte(acc_flags);
    let pierce = e.data_byte(acc_pierce);
    let cs = e.class_state.arrows.clone();
    let mut a = ArrowState {
        in_ground: e.data_bool(acc_in_ground),
        crit: flags & 1 != 0,
        pierce,
        shake_time: cs.shake_time,
        in_ground_time: cs.in_ground_time,
        dealt_damage: cs.dealt_damage,
        return_ticks: cs.return_ticks,
    };
    // isNoPhysics() on the client: ID_FLAGS
    let no_physics = flags & 2 != 0;
    let (water_inertia, trident_return) = if trident {
        let loyalty = e.info.acc("ThrownTrident", "ID_LOYALTY").map_or(0, |a| e.data_byte(a) as i32);
        (TRIDENT_WATER_INERTIA, Some(TridentReturn { loyalty, owner: owner_state(st, e) }))
    } else {
        (ARROW_WATER_INERTIA, None)
    };
    let mut after_no_physics = no_physics;
    st.remote_tick(cx, h, golem_sim::RemoteTraits::ARROW, |b, w, _| {
        b.no_physics = no_physics;
        let alive = b.arrow_tick(w, &mut a, water_inertia, trident_return);
        after_no_physics = b.no_physics;
        alive
    });
    // the synched state and the client fields the tick wrote
    if let Some(e) = st.store.get_mut(h) {
        if e.data_bool(acc_in_ground) != a.in_ground {
            e.set_data(acc_in_ground, EntityData::Boolean(a.in_ground));
        }
        // crit (setCritArrow) and the no-physics flag (setNoPhysics) live in ID_FLAGS
        let new_flags = (flags & !3) | (a.crit as i8) | ((after_no_physics as i8) << 1);
        if new_flags != flags {
            e.set_data(acc_flags, EntityData::Byte(new_flags));
        }
        if a.pierce != pierce {
            e.set_data(acc_pierce, EntityData::Byte(a.pierce));
        }
        e.class_state.arrows = ClassState {
            shake_time: a.shake_time,
            in_ground_time: a.in_ground_time,
            dealt_damage: a.dealt_damage,
            return_ticks: a.return_ticks,
        };
    }
    true
}

/// `getOwner()` as the client knows it: the entity whose id was the add packet's data, found by
/// UUID in the store, with what the loyalty return reads of it.
fn owner_state(st: &State, e: &Entity) -> Option<OwnerState> {
    let uuid = e.owner?;
    let (_, o) = st.store.all().find(|(_, o)| o.uuid == uuid)?;
    Some(OwnerState {
        alive: o.is_alive(),
        is_player: matches!(o.kind, Kind::LocalPlayer | Kind::RemotePlayer),
        // getEyePosition(): getEyeY() = getY() + getEyeHeight()
        eye: Vec3::new(o.position.x, o.position.y + o.dimensions.eye_height as f64, o.position.z),
        bb_width: o.dimensions.width,
    })
}

/// `getDimensions(pose)` when this file's classes size themselves from their data.
pub(super) fn dimensions(_e: &Entity, _pose: i32) -> Option<golem_sim::player::Dimensions> {
    None
}

/// `makeBoundingBox(position)` overrides.
pub(super) fn make_bounding_box(_e: &Entity, _p: golem_math::Vec3) -> Option<golem_math::AABB> {
    None
}

/// `AbstractArrow.onSyncedDataUpdated(accessor)`: `IN_GROUND` from the server (a data packet
/// notifies on every item it sets) starts the shake when the arrow is in the ground and not on its
/// first tick. The client's own `setInGround` does this in the tick (`golem_sim`).
pub(super) fn on_synced_data_updated(st: &mut State, _cx: &mut Ctx, h: H, id: u8) {
    let e = st.store.e(h);
    if e.info.acc("AbstractArrow", "IN_GROUND") != Some(id) || e.first_tick || e.class_state.arrows.shake_time > 0 || !e.data_bool(id) {
        return;
    }
    st.store.e_mut(h).class_state.arrows.shake_time = 7;
}

/// Client animation of living classes after `LivingEntity.tick()` (box changes).
pub(super) fn after_living_tick(_st: &mut State, _cx: &mut Ctx, _h: H) {}

/// Client-side per-entity state of the arrow classes (the fields of the Java entity that are not
/// synched data), stored on every [`Entity`] as `class_state.arrows`.
#[derive(Clone, Debug, Default)]
pub struct ClassState {
    /// `shakeTime`
    pub shake_time: i32,
    /// `inGroundTime`
    pub in_ground_time: i32,
    /// `ThrownTrident.dealtDamage` (set after more than 4 ticks in the ground; entity hits are not ported)
    pub dealt_damage: bool,
    /// `ThrownTrident.clientSideReturnTridentTickCount`
    pub return_ticks: i32,
}

/// `lerpMotion(movement)` (`AbstractArrow.lerpMotion`): the motion is set; an arrow in the ground
/// with a nonzero motion comes out of it (`setInGround(false)`). Handled for arrows only.
pub(super) fn lerp_motion(e: &mut Entity, movement: Vec3) -> bool {
    if !e.info.is("AbstractArrow") {
        return false;
    }
    // Entity.lerpMotion: setDeltaMovement(movement)
    e.delta_movement = movement;
    // life = 0 (server only)
    if let Some(acc) = e.info.acc("AbstractArrow", "IN_GROUND") {
        if e.data_bool(acc) && movement.length_sqr() > 0.0 {
            e.set_data(acc, EntityData::Boolean(false));
        }
    }
    true
}

/// `onInterpolationStart(handler)`: nothing for arrows.
pub(super) fn on_interpolation_start(_e: &mut Entity) {}

/// `setPos(x, y, z)` overrides: nothing for arrows.
pub(super) fn set_pos(_st: &mut State, _cx: &mut Ctx, _h: H, _p: golem_math::Vec3) -> bool {
    false
}
