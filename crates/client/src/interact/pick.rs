//! `Minecraft.pick` → `LocalPlayer.raycastHitResult` → `Entity.pick` / `BlockGetter.clip` /
//! `ProjectileUtil.getEntityHitResult`.

use super::block_entities::BlockEntities;
use super::world::Table;
use crate::client::Client;
use golem_math::{mth, BlockPos, Direction, Vec3, VoxelShape, AABB};
use golem_sim::clip::traverse_blocks;
use golem_sim::Attribute;
use golem_world::Level;

/// `Minecraft.hitResult`
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    /// `BlockHitResult.miss(location, direction, pos)`
    Miss { location: Vec3, direction: Direction, pos: BlockPos },
    Block { pos: BlockPos, direction: Direction, location: Vec3, inside: bool },
    Entity { id: i32, location: Vec3 },
}

impl Hit {
    /// `HitResult.getLocation()`
    pub fn location(&self) -> Vec3 {
        match *self {
            Hit::Miss { location, .. } | Hit::Block { location, .. } | Hit::Entity { location, .. } => location,
        }
    }
    /// The location's raw bits, for exact comparison against a tape.
    pub fn location_bits(&self) -> [u64; 3] {
        let l = self.location();
        [l.x.to_bits(), l.y.to_bits(), l.z.to_bits()]
    }
    pub fn is_miss(&self) -> bool {
        matches!(self, Hit::Miss { .. })
    }
}

/// What the ray-pick needs to know about another entity. This is the seam to the entity store
/// (`crate::entities`): it has to list the entities `Level.getEntities(player, box,
/// EntitySelector.CAN_BE_PICKED)` returns, in that order.
#[derive(Clone, Copy, Debug)]
pub struct PickEntity {
    pub id: i32,
    /// `getBoundingBox()`
    pub bb: AABB,
    /// `getPickRadius()`
    pub pick_radius: f32,
    /// `canBePickedFromInside()`
    pub can_be_picked_from_inside: bool,
    /// `entity.getRootVehicle() == player.getRootVehicle()`
    pub same_root_vehicle: bool,
}

/// Pickable entities intersecting `area`, in `Level.getEntities` order, from the entity store
/// (`entities::State::pickable_entities`).
pub(crate) fn pickable_entities(c: &Client, area: &AABB) -> Vec<PickEntity> {
    c.entities
        .pickable_entities(area)
        .into_iter()
        .map(|e| PickEntity { id: e.id, bb: e.bb, pick_radius: e.pick_radius, can_be_picked_from_inside: e.can_be_picked_from_inside, same_root_vehicle: e.same_root_vehicle })
        .collect()
}

/// `BlockGetter.clip(new ClipContext(from, to, OUTLINE, NONE, player))`
pub fn clip_outline(level: &Level, t: &Table, block_entities: &BlockEntities, from: Vec3, to: Vec3, held_item: Option<u32>) -> Hit {
    let hit = traverse_blocks(from, to, |pos| {
        let state = level.get(pos.x, pos.y, pos.z);
        if t.is_air(state) {
            // Air has an empty outline and no fluid: nothing to clip.
            return None;
        }
        // ShulkerBoxBlock.getShape: the block entity's lid box while it has one
        let shulker;
        let (shape, off) = match block_entities.get(pos) {
            Some(be) if t.instance_of(state, "ShulkerBoxBlock") => {
                let b = super::block_entities::shulker_box_shape(t, be, state);
                shulker = VoxelShape::create(b.min_x, b.min_y, b.min_z, b.max_x, b.max_y, b.max_z);
                (&shulker, Vec3::ZERO)
            }
            _ => t.outline(state, pos, held_item),
        };
        // clipWithInteractionOverride
        // VoxelShape.clip takes the block-local shape (moved by the state's offset, if any).
        let has_offset = off.x != 0.0 || off.y != 0.0 || off.z != 0.0;
        let local = if has_offset { shape.moved_by(off.x, off.y, off.z) } else { shape.view() };
        let result = local.clip(from, to, pos)?;
        let inter = t.interaction(state);
        if !inter.is_empty() {
            if let Some(hit_override) = inter.view().clip(from, to, pos) {
                if hit_override.location.subtract(from).length_sqr() < result.location.subtract(from).length_sqr() {
                    return Some(golem_math::BlockHitResult { direction: hit_override.direction, ..result });
                }
            }
        }
        // ClipContext.Fluid.NONE: the fluid shape is empty, so the block result stands.
        Some(result)
    });
    match hit {
        Some(h) => Hit::Block { pos: h.pos, direction: h.direction, location: h.location, inside: h.inside },
        None => {
            let delta = from.subtract(to);
            Hit::Miss { location: to, direction: Direction::get_approximate_nearest(delta.x, delta.y, delta.z), pos: BlockPos::containing(to.x, to.y, to.z) }
        }
    }
}

/// `level.clip(new ClipContext(from, to, Block.COLLIDER, Fluid.NONE, entity))`: the ray against
/// block collision shapes. APPROX: context-dependent collision shapes (scaffolding, powder snow)
/// use their context-free form.
pub fn clip_collider(level: &Level, t: &Table, from: Vec3, to: Vec3) -> Hit {
    let hit = traverse_blocks(from, to, |pos| {
        let state = level.get(pos.x, pos.y, pos.z);
        let shape = t.collision(state);
        if shape.is_empty() {
            return None;
        }
        let off = t.collision_offset(state, pos);
        let has_offset = off.x != 0.0 || off.y != 0.0 || off.z != 0.0;
        let local = if has_offset { shape.moved_by(off.x, off.y, off.z) } else { shape.view() };
        local.clip(from, to, pos)
    });
    match hit {
        Some(h) => Hit::Block { pos: h.pos, direction: h.direction, location: h.location, inside: h.inside },
        None => {
            let delta = from.subtract(to);
            Hit::Miss { location: to, direction: Direction::get_approximate_nearest(delta.x, delta.y, delta.z), pos: BlockPos::containing(to.x, to.y, to.z) }
        }
    }
}

/// The rotations `Entity.getViewVector(0.0F)` uses for the local player:
/// `(getViewXRot(0), getViewYRot(0))`.
/// * up to 26.2 `LocalPlayer.getViewXRot(a)` = `getXRot()`; `LocalPlayer.getViewYRot(a)` =
///   `getYRot()`, or while riding `LivingEntity.getViewYRot(0)` =
///   `rotLerp(0, yHeadRotO, yHeadRot)` = `yHeadRotO`;
/// * 26.3 `Entity.getViewXRot(0)` = `xRotO`, `LocalPlayer.getViewYRot(0)` = `getYRot(0)` = `yRotO`.
/// `yHeadRotO` is the value `LivingEntity.baseTick` took, with `LivingEntity.tick`'s
/// half-turn range check applied against the current `yHeadRot`. APPROX: Java runs that check
/// before `positionRider`; a boat turning its rider's head across the half-turn boundary in that
/// tick would be checked against the turned value here.
pub(crate) fn view_rot_0(c: &Client) -> Option<(f32, f32)> {
    let p = &c.play.as_ref()?.player;
    if c.v >= golem_proto::Version::V26_3 {
        return Some((p.x_rot_o, p.y_rot_o));
    }
    if c.entities.player_vehicle().is_none() {
        return Some((p.get_x_rot(), p.get_y_rot()));
    }
    let y_head_rot = p.y_head_rot;
    let mut y_head_rot_o = c.interact.y_head_rot_o;
    while y_head_rot - y_head_rot_o < -180.0 {
        y_head_rot_o -= 360.0;
    }
    while y_head_rot - y_head_rot_o >= 180.0 {
        y_head_rot_o += 360.0;
    }
    Some((p.get_x_rot(), mth::rot_lerpf(0.0, y_head_rot_o, y_head_rot)))
}

/// `ProjectileUtil.getHitResultOnViewVector(player, CAN_BE_PICKED, distance)` is a block hit:
/// a collider ray from `getEyePosition()` along `getViewVector(0.0F)` ([`view_rot_0`]), unless
/// an entity's box (margin 0) is crossed before the end of the ray.
/// APPROX: `clipIncludingBorder`'s world-border part is not modelled.
pub(crate) fn hit_on_view_vector_is_block(c: &Client, distance: f64) -> bool {
    let t = Table::get(c.v);
    let Some((x_rot, y_rot)) = view_rot_0(c) else { return false };
    let Some(pl) = c.play.as_ref() else { return false };
    let p = &pl.player;
    let view = golem_sim::LocalPlayer::calculate_view_vector(x_rot, y_rot).scale(distance);
    let from = p.get_eye_position();
    let mut to = from.add(view.x, view.y, view.z);
    let hit = clip_collider(&pl.level, t, from, to);
    if !hit.is_miss() {
        to = hit.location();
    }
    // getEntityHitResult(level, source, from, to, bb.expandTowards(delta).inflate(1), matching, 0)
    let area = p.get_bounding_box().expand_towards(view.x, view.y, view.z).inflate1(1.0);
    let entity_hit = pickable_entities(c, &area).into_iter().any(|e| e.bb.clip(from, to).is_some());
    !entity_hit && matches!(hit, Hit::Block { .. })
}

/// `ProjectileUtil.getEntityHitResult(except, from, to, box, matching, maxValue)`
fn get_entity_hit_result(c: &Client, from: Vec3, to: Vec3, area: &AABB, max_value: f64) -> Option<(i32, Vec3)> {
    let mut nearest = max_value;
    let mut hovered: Option<(i32, Vec3)> = None;
    for e in pickable_entities(c, area) {
        let bb = e.bb.inflate1(e.pick_radius as f64);
        let clip_point = bb.clip(from, to);
        if bb.contains(from) {
            if nearest >= 0.0 && e.can_be_picked_from_inside {
                hovered = Some((e.id, clip_point.unwrap_or(from)));
                nearest = 0.0;
            }
        } else if let Some(location) = clip_point {
            let dd = from.distance_to_sqr(location);
            if dd < nearest || nearest == 0.0 {
                if e.same_root_vehicle {
                    if nearest == 0.0 {
                        hovered = Some((e.id, location));
                    }
                } else {
                    hovered = Some((e.id, location));
                    nearest = dd;
                }
            }
        }
    }
    hovered
}

/// `LocalPlayer.filterHitResult`
fn filter_hit_result(hit: Hit, from: Vec3, max_range: f64) -> Hit {
    let location = hit.location();
    if !location.closer_than(from, max_range) {
        let direction = Direction::get_approximate_nearest(location.x - from.x, location.y - from.y, location.z - from.z);
        Hit::Miss { location, direction, pos: BlockPos::containing(location.x, location.y, location.z) }
    } else {
        hit
    }
}

/// `AttackRange.getClosesetHit(attacker, 1.0F, CAN_BE_PICKED)` with the local player as the
/// attacker (`ProjectileUtil.getHitEntitiesAlong(attacker, attackRange, matching, OUTLINE)`).
/// APPROX: `clipIncludingBorder`'s world-border clamp is not modelled.
fn attack_range_closest_hit(c: &mut Client, range: &golem_item::types::AttackRange) -> Option<Hit> {
    let t = Table::get(c.v);
    let held = crate::interact::hand::main_hand_item_id(c);
    let pl = c.play.as_mut()?;
    let p = &mut pl.player;
    let creative = p.game_mode() == golem_sim::GameMode::Creative;
    // effectiveMinRange / effectiveMaxRange (a Player)
    let (min_range, max_range) = if creative { (range.min_creative_reach, range.max_creative_reach) } else { (range.min_reach, range.max_reach) };
    // getHeadLookAngle() = calculateViewVector(getXRot(), getYHeadRot())
    let look = golem_sim::LocalPlayer::calculate_view_vector(p.get_x_rot(), p.y_head_rot);
    let eye_position = p.get_eye_position();
    let from = eye_position.add_vec(look.scale(min_range as f64));
    // getKnownMovement() of a player without passengers = getDeltaMovement()
    let movement_component = p.get_delta_movement().dot(look);
    let to = eye_position.add_vec(look.scale(max_range as f64 + 0.0f64.max(movement_component)));
    let entity_margin = range.hitbox_margin;
    // getEyePosition(partial) with partial 1.0: Mth.lerp(1.0, xo, x), ...
    let pos = p.position();
    let attacker_pos = Vec3::new(mth::lerp(1.0, p.xo, pos.x), mth::lerp(1.0, p.yo, pos.y) + p.get_eye_height() as f64, mth::lerp(1.0, p.zo, pos.z));
    // getHitEntitiesAlong(source, origin = eyePosition, from, matching, to, entityMargin, OUTLINE)
    let origin = eye_position;
    let mut to = to;
    let hit_result = clip_outline(&pl.level, t, &c.interact.block_entities, origin, to, held);
    if !hit_result.is_miss() {
        to = hit_result.location();
        if origin.distance_to_sqr(to) < origin.distance_to_sqr(from) {
            return Some(hit_result);
        }
    }
    let m = entity_margin as f64;
    let search_area = AABB::of_size(from, m, m, m).expand_towards_vec(to.subtract(from)).inflate1(1.0);
    // getManyEntityHitResult(level, source, from, to, searchArea, matching, entityMargin, OUTLINE, true)
    let mut targets: Vec<(i32, Vec3)> = Vec::new();
    for e in pickable_entities(c, &search_area) {
        let entity_bb = e.bb;
        if entity_bb.contains(from) {
            targets.push((e.id, from));
        } else if let Some(exact_hit) = entity_bb.clip(from, to) {
            targets.push((e.id, exact_hit));
        } else if !(entity_margin <= 0.0) {
            if let Some(outside_hit_position) = entity_bb.inflate1(entity_margin as f64).clip(from, to) {
                let mut towards_target = entity_bb.center();
                let pl = c.play.as_ref()?;
                let hit = clip_outline(&pl.level, t, &c.interact.block_entities, outside_hit_position, towards_target, held);
                if !hit.is_miss() {
                    towards_target = hit.location();
                }
                if let Some(surface_hit) = entity_bb.clip(outside_hit_position, towards_target) {
                    targets.push((e.id, surface_hit));
                }
            }
        }
    }
    if targets.is_empty() {
        return Some(hit_result);
    }
    // the target nearest to getEyePosition(partial)
    let mut entity = None;
    let mut closest_distance = f64::MAX;
    for (id, location) in targets {
        let distance = attacker_pos.distance_to_sqr(location);
        if distance < closest_distance {
            closest_distance = distance;
            entity = Some(Hit::Entity { id, location });
        }
    }
    if entity.is_some() {
        return entity;
    }
    let eye_gaze = look;
    let miss_position = attacker_pos.add_vec(eye_gaze);
    Some(Hit::Miss { location: miss_position, direction: Direction::get_approximate_nearest(eye_gaze.x, eye_gaze.y, eye_gaze.z), pos: BlockPos::containing(miss_position.x, miss_position.y, miss_position.z) })
}

/// `LocalPlayer.raycastHitResult(1.0F, player)` — the camera entity is the player.
pub(crate) fn raycast_hit_result(c: &mut Client) -> Option<Hit> {
    // ItemStack itemStack = getActiveItem(): EMPTY for a spectator, the use item while using one,
    // else the main hand item
    let attack_range = {
        let pl = c.play.as_ref()?;
        let active = if pl.player.is_spectator() {
            None
        } else if pl.player.is_using_item() {
            Some(&c.interact.use_item)
        } else {
            Some(crate::interact::hand::held(c, crate::interact::hand::Hand::Main))
        };
        match active.and_then(|s| if s.is_empty() { None } else { s.get(golem_item::Kind::AttackRange, c.v) }) {
            Some(golem_item::Value::AttackRange(r)) => Some(r.clone()),
            _ => None,
        }
    };
    let block_interaction_range = c.play.as_mut()?.player.get_attribute_value(Attribute::BlockInteractionRange);
    if let Some(range) = attack_range {
        let mut hit = attack_range_closest_hit(c, &range);
        if let Some(h @ (Hit::Block { .. } | Hit::Miss { .. })) = hit {
            let p = &c.play.as_ref()?.player;
            let pos = p.position();
            let eye = Vec3::new(mth::lerp(1.0, p.xo, pos.x), mth::lerp(1.0, p.yo, pos.y) + p.get_eye_height() as f64, mth::lerp(1.0, p.zo, pos.z));
            hit = Some(filter_hit_result(h, eye, block_interaction_range));
        }
        if let Some(h) = hit {
            if !h.is_miss() {
                return Some(h);
            }
        }
    }
    let t = Table::get(c.v);
    let held = crate::interact::hand::main_hand_item_id(c);
    let pl = c.play.as_mut()?;
    let p = &mut pl.player;
    let block_interaction_range = p.get_attribute_value(Attribute::BlockInteractionRange);
    let entity_interaction_range = p.get_attribute_value(Attribute::EntityInteractionRange);

    // pick(cameraEntity, blockInteractionRange, entityInteractionRange, partialTicks)
    let mut max_distance = block_interaction_range.max(entity_interaction_range);
    let mut max_distance_sq = mth::square(max_distance);
    // Entity.getEyePosition(1.0F): Mth.lerp(1.0, xo, x), ...
    let pos = p.position();
    let from = Vec3::new(mth::lerp(1.0, p.xo, pos.x), mth::lerp(1.0, p.yo, pos.y) + p.get_eye_height() as f64, mth::lerp(1.0, p.zo, pos.z));
    // Entity.pick(maxDistance, 1.0F, false)
    // getViewVector(1.0F): LocalPlayer.getViewYRot is yHeadRot while riding
    let view = p.get_view_vector();
    let to = from.add(view.x * max_distance, view.y * max_distance, view.z * max_distance);
    let block_hit = clip_outline(&pl.level, t, &c.interact.block_entities, from, to, held);
    let block_distance_sq = block_hit.location().distance_to_sqr(from);
    if !block_hit.is_miss() {
        max_distance_sq = block_distance_sq;
        max_distance = max_distance_sq.sqrt();
    }
    let direction = view;
    let to = from.add(direction.x * max_distance, direction.y * max_distance, direction.z * max_distance);
    let area = pl.player.get_bounding_box().expand_towards_vec(direction.scale(max_distance)).inflate(1.0, 1.0, 1.0);
    let entity_hit = get_entity_hit_result(c, from, to, &area, max_distance_sq);
    Some(match entity_hit {
        Some((id, location)) if location.distance_to_sqr(from) < block_distance_sq => filter_hit_result(Hit::Entity { id, location }, from, entity_interaction_range),
        _ => filter_hit_result(block_hit, from, block_interaction_range),
    })
}
