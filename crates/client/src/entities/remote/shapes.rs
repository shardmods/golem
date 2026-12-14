//! Client ticks and box rules of: Classes whose box comes from synched data or a client animation: `AbstractCubeMob` (slime, magma cube, sulfur cube; `Slime` in 26.1.2), `Pufferfish`, `Phantom`, `ArmorStand`, `Interaction`, `AreaEffectCloud`, `Shulker` (peek, setPos), and goldens for `BlockAttachedEntity` (item frames, paintings, leash knots, ported in entities/attached.rs).
//!
//! Gate: `crates/client/golden/java/egolden/ticks/*Ticks.java` -> `crates/client/data/ticks/<ver>/`,
//! checked by `crates/client/src/entities/golden.rs`.
//!
//! The Java sources (26.2; 26.1.2 and 26.3 differ only where noted):
//! * cube mobs: `getDefaultDimensions(pose) = getType().getDimensions().scale(getSize())`
//!   (26.1.2 `Slime`: `super.getDefaultDimensions(pose).scale(getSize())`, the same for a
//!   non-baby), `onSyncedDataUpdated(ID_SIZE)`: `refreshDimensions()`, `setYRot(yHeadRot)`,
//!   `yBodyRot = yHeadRot` (the water splash it may start is a particle effect and is not ported).
//! * `Pufferfish`: `super.getDefaultDimensions(pose).scale(0.5 / 0.7 / 1.0 by PUFF_STATE)`; its
//!   constructor calls `refreshDimensions()` (state 0: scaled by 0.5 from the start).
//! * `Phantom`: `getDefaultDimensions(pose).scale(1.0F + 0.15F * size)`.
//! * `ArmorStand`: marker (flag 16) `fixed(0, 0)`; small (flag 1, which is `isBaby()`)
//!   `type.scale(0.5).withEyeHeight(0.9875)`; else the type's dimensions.
//! * `Interaction`: `scalable(width, height)` from its synched data (the box too); `AreaEffectCloud`:
//!   `scalable(radius * 2, 0.5)` (no scale attribute on either).
//! * `Shulker`: `makeBoundingBox` is the peek box `getProgressAabb(getScale(), face.opposite(),
//!   physicalPeek, position)` with the animated `currentPeekAmount`; `tick()` moves that amount
//!   towards the synched peek (`updatePeekAmount`) and runs `onPeekAmountChange` on a change;
//!   `setPos` snaps to the block centre, resets the peek on a block change and starts the client
//!   teleport bookkeeping. The 26.2 and 26.3 `getDefaultDimensions` adds the peek height to a
//!   shulker attached to the floor (26.1.2 has none, `refreshDimensions` only in 26.2+).
//!   Not ported: the entity push of `onPeekAmountChange` (`entity.move(MoverType.SHULKER, ...)` for
//!   the entities the lid sweeps), which golem has no client-side move for.

use golem::version::Version;
use golem_math::{mth, BlockPos, Direction, Vec3, AABB};
use golem_proto::cb::entity_data::EntityData;
use golem_sim::player::Dimensions;

use super::super::entity::{pose, Entity, H};
use super::super::{Ctx, State};

/// The class's `tick()` when this file ports it; false leaves the entity to the generic tick.
pub(super) fn tick(_st: &mut State, _cx: &mut Ctx, _h: H) -> bool {
    false
}

/// Cube mobs: `AbstractCubeMob` (26.2 and later) or `Slime` (26.1.2, with `MagmaCube`).
fn is_cube(e: &Entity) -> bool {
    e.info.is("AbstractCubeMob") || e.info.is("Slime")
}

/// `getSize()`: the cube mob's `ID_SIZE` (default 1).
fn cube_size(e: &Entity) -> i32 {
    let acc = e.info.acc("AbstractCubeMob", "ID_SIZE").or_else(|| e.info.acc("Slime", "ID_SIZE"));
    acc.map_or(1, |a| e.data_int(a, 1))
}

/// `Pufferfish.getScale(state)`
fn puffer_scale(state: i32) -> f32 {
    match state {
        0 => 0.5,
        1 => 0.7,
        _ => 1.0,
    }
}

/// `Shulker.getAttachFace()`: `DATA_ATTACH_FACE_ID` (default down).
fn shulker_face(e: &Entity) -> Direction {
    match e.info.acc("Shulker", "DATA_ATTACH_FACE_ID").and_then(|a| e.data(a)) {
        Some(EntityData::Direction(d)) => Direction::VALUES[*d as usize],
        _ => Direction::Down,
    }
}

/// `Shulker.getRawPeekAmount()`: `DATA_PEEK_ID` (a byte, default 0).
fn shulker_raw_peek(e: &Entity) -> i32 {
    e.info.acc("Shulker", "DATA_PEEK_ID").map_or(0, |a| e.data_byte(a) as i32)
}

/// `getDimensions(pose)` of the classes this file sizes from their data (the scale attribute
/// included for the living ones); `None` leaves it to the generic code.
pub(super) fn dimensions(e: &Entity, pose_: i32) -> Option<Dimensions> {
    // Interaction.getDimensions(pose) and AreaEffectCloud.getDimensions(pose): no pose, no scale
    if e.info.is("Interaction") {
        let w = e.info.acc("Interaction", "DATA_WIDTH_ID").map_or(1.0, |a| e.data_float(a, 1.0));
        let h = e.info.acc("Interaction", "DATA_HEIGHT_ID").map_or(1.0, |a| e.data_float(a, 1.0));
        return Some(Dimensions::scalable(w, h, h * 0.85));
    }
    if e.info.is("AreaEffectCloud") {
        let r = e.info.acc("AreaEffectCloud", "DATA_RADIUS").map_or(3.0, |a| e.data_float(a, 3.0));
        let h = 0.5f32;
        return Some(Dimensions::scalable(r * 2.0, h, h * 0.85));
    }
    // LivingEntity.getDimensions(pose): SLEEPING_DIMENSIONS (the generic code)
    if pose_ == pose::SLEEPING {
        return None;
    }
    let base = if is_cube(e) {
        // AbstractCubeMob.getDefaultDimensions: the type's dimensions scaled by the size
        e.info.dimensions.scale(cube_size(e) as f32)
    } else if e.info.is("Pufferfish") {
        let state = e.info.acc("Pufferfish", "PUFF_STATE").map_or(0, |a| e.data_int(a, 0));
        e.info.dimensions.scale(puffer_scale(state))
    } else if e.info.is("Phantom") {
        // Phantom.getDefaultDimensions: originalDimensions.scale(1.0F + 0.15F * size)
        let size = e.info.acc("Phantom", "ID_SIZE").map_or(0, |a| e.data_int(a, 0));
        e.info.dimensions.scale(1.0f32 + 0.15f32 * size as f32)
    } else if e.info.is("ArmorStand") {
        // ArmorStand.getDefaultDimensions -> getDimensionsMarker(isMarker)
        let flags = e.info.acc("ArmorStand", "DATA_CLIENT_FLAGS").map_or(0, |a| e.data_byte(a) as u8);
        if flags & 16 != 0 {
            Dimensions::fixed(0.0, 0.0, 0.0)
        } else if flags & 1 != 0 {
            // isBaby() is isSmall(): BABY_DIMENSIONS = type.scale(0.5).withEyeHeight(0.9875F)
            Dimensions { eye_height: 0.9875, ..e.info.dimensions.scale(0.5) }
        } else {
            e.info.dimensions
        }
    } else if e.info.is("Shulker") {
        // Shulker.getDefaultDimensions: while attached to the floor with an open lid (26.2 and
        // later, the flag set by the tick) the height is scaled by 1 + peek; LivingEntity's
        // type dimensions otherwise
        let s = &e.class_state.shapes;
        if !s.peek_dimensions || shulker_face(e) != Direction::Down || s.peek <= 0.0 {
            return None;
        }
        // EntityDimensions.scale(1.0F, heightScaleFactor): not fixed, the height and eye height
        let f = 1.0f32 + s.peek;
        let d = e.info.dimensions;
        Dimensions { width: d.width, height: d.height * f, eye_height: d.eye_height * f, fixed: false }
    } else {
        return None;
    };
    // LivingEntity.getDimensions(pose): getDefaultDimensions(pose).scale(getScale())
    Some(base.scale(e.scale()))
}

/// `Mth.sin` of the peek amount: `getPhysicalPeek(amount)`.
fn physical_peek(amount: f32) -> f32 {
    0.5 - mth::sinf((0.5 + amount) * std::f32::consts::PI) * 0.5
}

/// `Shulker.getProgressDeltaAabb(size, direction, progressFrom, progressTo, position)`.
fn progress_delta_aabb(size: f32, dir: Direction, from: f32, to: f32, p: Vec3) -> AABB {
    let s = size as f64;
    let bottom_center = AABB::new(-s * 0.5, 0.0, -s * 0.5, s * 0.5, s, s * 0.5);
    let max_movement = from.max(to) as f64;
    let min_movement = from.min(to) as f64;
    let (dx, dy, dz) = (dir.step_x() as f64, dir.step_y() as f64, dir.step_z() as f64);
    let aabb = bottom_center.expand_towards(dx * max_movement * s, dy * max_movement * s, dz * max_movement * s).contract(
        -dx * (1.0 + min_movement) * s,
        -dy * (1.0 + min_movement) * s,
        -dz * (1.0 + min_movement) * s,
    );
    aabb.move_by(p.x, p.y, p.z)
}

/// `makeBoundingBox(position)` overrides.
pub(super) fn make_bounding_box(e: &Entity, p: Vec3) -> Option<AABB> {
    if e.info.is("Interaction") {
        return dimensions(e, pose::STANDING).map(|d| d.make_bounding_box(p.x, p.y, p.z));
    }
    if e.info.is("Pufferfish") {
        // the game's field `dimensions` is refreshed by the constructor (state 0 at 0.5 scale)
        return Some(e.get_dimensions(e.pose()).make_bounding_box(p.x, p.y, p.z));
    }
    if e.info.is("Shulker") {
        // Shulker.makeBoundingBox: getProgressAabb(getScale(), getAttachFace().opposite(), physicalPeek, p)
        let phys = physical_peek(e.class_state.shapes.peek);
        return Some(progress_delta_aabb(e.scale(), shulker_face(e).opposite(), -1.0, phys, p));
    }
    None
}

/// `onSyncedDataUpdated(accessor)` of this file's classes (after the generic handling).
pub(super) fn on_synced_data_updated(st: &mut State, _cx: &mut Ctx, h: H, id: u8) {
    let e = st.store.e(h);
    let size_id = e.info.acc("AbstractCubeMob", "ID_SIZE").or_else(|| e.info.acc("Slime", "ID_SIZE"));
    let resize = size_id == Some(id)
        || e.info.acc("Phantom", "ID_SIZE") == Some(id)
        || e.info.acc("Pufferfish", "PUFF_STATE") == Some(id)
        || e.info.acc("ArmorStand", "DATA_CLIENT_FLAGS") == Some(id)
        || e.info.acc("Interaction", "DATA_WIDTH_ID") == Some(id)
        || e.info.acc("Interaction", "DATA_HEIGHT_ID") == Some(id)
        || e.info.acc("AreaEffectCloud", "DATA_RADIUS") == Some(id);
    let face = e.info.acc("Shulker", "DATA_ATTACH_FACE_ID") == Some(id);
    let cube_size_changed = size_id == Some(id) && is_cube(e);
    if resize {
        st.refresh_dimensions(h);
    }
    if cube_size_changed {
        // AbstractCubeMob.onSyncedDataUpdated: setYRot(yHeadRot); yBodyRot = yHeadRot
        let e = st.store.e_mut(h);
        let y_head = e.y_head_rot;
        e.set_y_rot(y_head);
        e.y_body_rot = y_head;
    }
    if face {
        // Shulker.onSyncedDataUpdated(DATA_ATTACH_FACE_ID): setBoundingBox(makeBoundingBox())
        let e = st.store.e(h);
        let bb = e.make_bounding_box_at(e.position);
        st.store.e_mut(h).bb = bb;
    }
}

/// `Shulker.onPeekAmountChange()`: `reapplyPosition()`, `refreshDimensions()` (26.2 and later),
/// then the entity push (not ported, see the module docs).
fn shulker_on_peek_amount_change(st: &mut State, cx: &mut Ctx, h: H) {
    // reapplyPosition(): setPos(position), which is the Shulker's own setPos
    let p = st.store.e(h).position;
    st.set_pos(cx, h, p);
    if st.store.e(h).class_state.shapes.peek_dimensions {
        st.refresh_dimensions(h);
    }
}

/// Client animation of living classes run after `LivingEntity.tick()` (box changes): the
/// Shulker's `tick()` (`updatePeekAmount`, `onPeekAmountChange`, the client teleport countdown),
/// and the Pufferfish's dimensions as its constructor and data changes left them.
pub(super) fn after_living_tick(st: &mut State, cx: &mut Ctx, h: H) {
    if st.store.e(h).info.is("Pufferfish") {
        // the game's field equals getDimensions(pose) after every change; the add packet is
        // placed before the first tick, which the constructor refresh would have covered
        let e = st.store.e(h);
        if e.dimensions != e.get_dimensions(e.pose()) {
            st.refresh_dimensions(h);
        }
    }
    if !st.store.e(h).info.is("Shulker") {
        return;
    }
    st.store.e_mut(h).class_state.shapes.peek_dimensions = cx.v >= Version::V26_2;
    // Shulker.tick(): updatePeekAmount(), then onPeekAmountChange() on a change
    let raw = shulker_raw_peek(st.store.e(h));
    let changed = {
        let s = &mut st.store.e_mut(h).class_state.shapes;
        s.peek_old = s.peek;
        let target = raw as f32 * 0.01f32;
        if s.peek == target {
            false
        } else {
            s.peek = if s.peek > target { mth::clampf(s.peek - 0.05f32, target, 1.0) } else { mth::clampf(s.peek + 0.05f32, 0.0, target) };
            true
        }
    };
    if changed {
        shulker_on_peek_amount_change(st, cx, h);
    }
    // client side: clientSideTeleportInterpolation counts down, clientOldAttachPosition is
    // forgotten when it is over
    let s = &mut st.store.e_mut(h).class_state.shapes;
    if s.teleport_interpolation > 0 {
        s.teleport_interpolation -= 1;
    } else {
        s.old_attach_position = None;
    }
}

/// Client-side per-entity state this file's classes keep between ticks (fields of the Java
/// entity that are not synched data), stored on every [`Entity`] as `class_state.shapes`.
#[derive(Clone, Debug, Default)]
pub struct ClassState {
    /// `Shulker.currentPeekAmount` / `currentPeekAmountO`: the lid's animated amount, 0 to 1.
    pub peek: f32,
    pub peek_old: f32,
    /// `Shulker.clientOldAttachPosition` / `clientSideTeleportInterpolation`.
    pub old_attach_position: Option<BlockPos>,
    pub teleport_interpolation: i32,
    /// The shulker's dimensions include the peek height (26.2 and later), set by its tick.
    pub peek_dimensions: bool,
}

/// `lerpMotion(movement)` overrides: true when handled (the generic one sets the delta).
pub(super) fn lerp_motion(_e: &mut Entity, _movement: golem_math::Vec3) -> bool {
    false
}

/// `onInterpolationStart(handler)` (26.3 `Entity.onInterpolationStart`; 26.2 the handler's
/// `onInterpolationStart` callback): runs when a position packet starts a new interpolation.
pub(super) fn on_interpolation_start(_e: &mut Entity) {}

/// `Shulker.setPos(x, y, z)`: a shulker not riding anything is put on the centre of the block
/// of (x, floor(y + 0.5), z); moving it to another block resets the lid (`DATA_PEEK_ID` = 0) and
/// starts the client teleport bookkeeping (`clientOldAttachPosition`, the interpolation countdown
/// and `xOld`/`yOld`/`zOld`) unless it is a passenger or the old position is already remembered.
pub(super) fn set_pos(st: &mut State, _cx: &mut Ctx, h: H, p: Vec3) -> bool {
    if !st.store.e(h).info.is("Shulker") {
        return false;
    }
    let old_block = st.store.e(h).block_position;
    let passenger = st.store.e(h).vehicle.is_some();
    // Entity.setPos(x, y, z): setPosRaw(x, y, z); setBoundingBox(makeBoundingBox())
    let target = if passenger {
        p
    } else {
        Vec3::new(mth::floor(p.x) as f64 + 0.5, mth::floor(p.y + 0.5) as f64, mth::floor(p.z) as f64 + 0.5)
    };
    let always = State::always_ticking(st.store.e(h));
    st.store.set_pos_raw(h, target.x, target.y, target.z, always);
    let e = st.store.e_mut(h);
    e.bb = e.make_bounding_box_at(e.position);
    // tickCount != 0: a block change resets the peek and starts the teleport bookkeeping
    if e.tick_count != 0 && e.block_position != old_block {
        if let Some(acc) = e.info.acc("Shulker", "DATA_PEEK_ID") {
            e.set_data(acc, EntityData::Byte(0));
        }
        if !passenger && e.class_state.shapes.old_attach_position != Some(e.block_position) {
            e.class_state.shapes.old_attach_position = Some(old_block);
            e.class_state.shapes.teleport_interpolation = 6;
            e.xo = e.position.x;
            e.yo = e.position.y;
            e.zo = e.position.z;
        }
    }
    true
}
