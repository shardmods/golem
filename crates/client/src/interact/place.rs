//! Block placement: `BlockPlaceContext` and `BlockItem.useOn` / `place` (with the hooks
//! `BlockItem` subclasses override, dispatched through [`super::items`]).

use super::blocks::{self, Lv, UseHit};
use super::hand::Hand;
use super::items;
use super::level;
use super::result::IResult;
use super::world::Table;
use crate::client::Client;
use golem_item::Kind;
use golem_math::shapes::{join_is_not_empty, BooleanOp};
use golem_math::{mth, BlockPos, Direction, Vec3, VoxelShape};
use golem_proto::item::ItemStack;

/// `BlockPlaceContext` (a `UseOnContext` with a player).
#[derive(Clone, Debug)]
pub struct PlaceCtx {
    pub hand: Hand,
    /// `getItemInHand()`: a copy of the stack; `BlockItem.place` shrinks the real one.
    pub item: ItemStack,
    /// The hit result (`getHitResult()`).
    pub hit: UseHit,
    relative_pos: BlockPos,
    replace_clicked: bool,
    /// The player's `getYRot()` / `getXRot()` and `isSecondaryUseActive()` when the context was made.
    pub y_rot: f32,
    pub x_rot: f32,
    pub secondary_use: bool,
}

impl PlaceCtx {
    /// `new BlockPlaceContext(level, player, hand, itemInHand, hitResult)`
    pub fn new(lv: &Lv, hand: Hand, item: ItemStack, hit: UseHit) -> PlaceCtx {
        let mut ctx = PlaceCtx {
            hand,
            item,
            hit,
            relative_pos: hit.pos.relative(hit.direction),
            // field initializer: canBeReplaced(this) below still sees `true`
            replace_clicked: true,
            y_rot: lv.player.get_y_rot(),
            x_rot: lv.player.get_x_rot(),
            secondary_use: lv.player.is_shift_key_down(),
        };
        ctx.replace_clicked = blocks::can_be_replaced(lv, lv.get(hit.pos), &ctx);
        ctx
    }

    /// `BlockPlaceContext.at(context, pos, direction)`
    pub fn at(&self, lv: &Lv, pos: BlockPos, direction: Direction) -> PlaceCtx {
        let location = Vec3::new(
            pos.x as f64 + 0.5 + direction.step_x() as f64 * 0.5,
            pos.y as f64 + 0.5 + direction.step_y() as f64 * 0.5,
            pos.z as f64 + 0.5 + direction.step_z() as f64 * 0.5,
        );
        let mut ctx = PlaceCtx::new(lv, self.hand, self.item.clone(), UseHit { pos, direction, location, inside: false });
        // the player of the original context
        ctx.y_rot = self.y_rot;
        ctx.x_rot = self.x_rot;
        ctx.secondary_use = self.secondary_use;
        ctx
    }

    /// `getClickedPos()`
    pub fn clicked_pos(&self) -> BlockPos {
        if self.replace_clicked {
            self.hit.pos
        } else {
            self.relative_pos
        }
    }
    /// `getClickedFace()`
    pub fn clicked_face(&self) -> Direction {
        self.hit.direction
    }
    /// `getClickLocation()`
    pub fn click_location(&self) -> Vec3 {
        self.hit.location
    }
    /// `isInside()`
    pub fn is_inside(&self) -> bool {
        self.hit.inside
    }
    /// `replacingClickedOnBlock()`
    pub fn replacing_clicked_on_block(&self) -> bool {
        self.replace_clicked
    }
    /// `canPlace()`
    pub fn can_place(&self, lv: &Lv) -> bool {
        self.replace_clicked || blocks::can_be_replaced(lv, lv.get(self.clicked_pos()), self)
    }
    /// `getHorizontalDirection()`: `player.getDirection()` = `Direction.fromYRot(getYRot())`
    pub fn horizontal_direction(&self) -> Direction {
        Direction::from_y_rot(self.y_rot as f64)
    }
    /// `getRotation()`
    pub fn rotation(&self) -> f32 {
        self.y_rot
    }
    /// `isSecondaryUseActive()`
    pub fn is_secondary_use_active(&self) -> bool {
        self.secondary_use
    }
    /// `getNearestLookingDirection()`
    pub fn nearest_looking_direction(&self) -> Direction {
        ordered_by_nearest(self.x_rot, self.y_rot)[0]
    }
    /// `getNearestLookingVerticalDirection()`: `Direction.getFacingAxis(player, Y)`
    pub fn nearest_looking_vertical_direction(&self) -> Direction {
        if self.x_rot < 0.0 {
            Direction::Up
        } else {
            Direction::Down
        }
    }
    /// `getNearestLookingDirections()`
    pub fn nearest_looking_directions(&self) -> [Direction; 6] {
        let mut directions = ordered_by_nearest(self.x_rot, self.y_rot);
        if self.replace_clicked {
            return directions;
        }
        let clicked_face = self.clicked_face();
        let mut index = 0;
        while index < directions.len() && directions[index] != clicked_face.opposite() {
            index += 1;
        }
        if index > 0 {
            directions.copy_within(0..index, 1);
            directions[0] = clicked_face.opposite();
        }
        directions
    }
}

/// `Direction.orderedByNearest(entity)` with the entity's `getViewXRot(1)` / `getViewYRot(1)`
/// (for the local player not riding anything: its x / y rotation).
pub fn ordered_by_nearest(x_rot: f32, y_rot: f32) -> [Direction; 6] {
    let pitch = x_rot * (std::f64::consts::PI as f32 / 180.0);
    let yaw = -y_rot * (std::f64::consts::PI as f32 / 180.0);
    let pitch_sin = mth::sin(pitch as f64);
    let pitch_cos = mth::cos(pitch as f64);
    let yaw_sin = mth::sin(yaw as f64);
    let yaw_cos = mth::cos(yaw as f64);
    let x_pos = yaw_sin > 0.0;
    let y_pos = pitch_sin < 0.0;
    let z_pos = yaw_cos > 0.0;
    let x_yaw = if x_pos { yaw_sin } else { -yaw_sin };
    let y_mag = if y_pos { -pitch_sin } else { pitch_sin };
    let z_yaw = if z_pos { yaw_cos } else { -yaw_cos };
    let x_mag = x_yaw * pitch_cos;
    let z_mag = z_yaw * pitch_cos;
    let axis_x = if x_pos { Direction::East } else { Direction::West };
    let axis_y = if y_pos { Direction::Up } else { Direction::Down };
    let axis_z = if z_pos { Direction::South } else { Direction::North };
    let mk = |a: Direction, b: Direction, c: Direction| [a, b, c, c.opposite(), b.opposite(), a.opposite()];
    if x_yaw > z_yaw {
        if y_mag > x_mag {
            mk(axis_y, axis_x, axis_z)
        } else if z_mag > y_mag {
            mk(axis_x, axis_z, axis_y)
        } else {
            mk(axis_x, axis_y, axis_z)
        }
    } else if y_mag > z_mag {
        mk(axis_y, axis_z, axis_x)
    } else if x_mag > y_mag {
        mk(axis_z, axis_x, axis_y)
    } else {
        mk(axis_z, axis_y, axis_x)
    }
}

/// `CollisionGetter.isUnobstructed(state, pos, CollisionContext.placementContext(player))`.
pub fn is_unobstructed(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let t = lv.t;
    // getCollisionShape(level, pos, placementContext): the two blocks that ask the context check
    // `context.isPlacement()` first and answer Shapes.empty() (ScaffoldingBlock, PowderSnowBlock);
    // powder snow's context-free shape is empty already. Every other shape ignores the context.
    if t.scaffolding.is_some() && Some(t.block_of(state)) == t.scaffolding {
        return true;
    }
    let shape = t.collision(state);
    if shape.is_empty() {
        return true;
    }
    let off = t.collision_offset(state, pos);
    let moved = shape.moved_with_offset(off, pos);
    // isUnobstructed(null, shape): every entity that blocksBuilding and is not a spectator
    let mut boxes = Vec::new();
    if !lv.player.is_spectator() {
        boxes.push(lv.player.get_bounding_box());
    }
    {
        use golem_math::direction::Axis;
        let b = golem_math::AABB::new(moved.min(Axis::X), moved.min(Axis::Y), moved.min(Axis::Z), moved.max(Axis::X), moved.max(Axis::Y), moved.max(Axis::Z));
        boxes.extend(super::entity::building_blockers(lv.c, &b));
    }
    for bb in boxes {
        let entity = VoxelShape::create(bb.min_x, bb.min_y, bb.min_z, bb.max_x, bb.max_y, bb.max_z);
        if join_is_not_empty(moved, entity.view(), BooleanOp::And) {
            return false;
        }
    }
    true
}

/// `BlockItem.useOn(context)`
pub(crate) fn block_item_use_on(c: &mut Client, hand: Hand, hit: &UseHit) -> IResult {
    let Some(lv) = Lv::new(c) else { return IResult::Pass };
    let item = crate::interact::hand::held(c, hand).clone();
    let ctx = PlaceCtx::new(&lv, hand, item.clone(), *hit);
    let place_result = place(c, ctx);
    if c.v >= golem_proto::Version::V26_3 {
        // 26.3: placeResult, else super.useOn(context) (Item.useOn: block transformers), else the
        // consumable's use
        if place_result.consumes_action() {
            return place_result;
        }
        let result = items::item_use_on_default(c, hand, hit);
        if result.consumes_action() {
            return result;
        }
        return if item.has(Kind::Consumable, c.v) { items::item_use_default(c, hand) } else { place_result };
    }
    if !place_result.consumes_action() && item.has(Kind::Consumable, c.v) {
        // super.use(level, player, hand): Item.use
        items::item_use_default(c, hand)
    } else {
        place_result
    }
}

/// `BlockItem.place(placeContext)`
pub(crate) fn place(c: &mut Client, place_context: PlaceCtx) -> IResult {
    let t = Table::get(c.v);
    let item = place_context.item.item;
    let (ctx, placement_state) = {
        let Some(lv) = Lv::new(c) else { return IResult::Fail };
        // getBlock().isEnabled(enabledFeatures): vanilla features
        if !place_context.can_place(&lv) {
            return IResult::Fail;
        }
        let Some(ctx) = items::update_placement_context(&lv, item, place_context) else { return IResult::Fail };
        let Some(state) = items::get_placement_state(&lv, item, &ctx) else { return IResult::Fail };
        (ctx, state)
    };
    if !items::place_block(c, item, &ctx, placement_state) {
        return IResult::Fail;
    }
    let pos = ctx.clicked_pos();
    let Some(placed_state) = c.play.as_ref().map(|pl| pl.level.get(pos.x, pos.y, pos.z)) else { return IResult::Fail };
    if t.same_block(placed_state, placement_state) {
        // updateBlockStateFromTag: BLOCK_STATE component
        let placed_state = update_block_state_from_tag(c, pos, &ctx.item, placed_state);
        // updateCustomBlockEntityTag / updateBlockEntityComponents: block entity data only
        blocks::set_placed_by(c, pos, placed_state, &ctx.item);
    }
    // itemStack.consume(1, player)
    let infinite = c.play.as_ref().map(|pl| pl.player.abilities().instabuild).unwrap_or(false);
    if !infinite {
        let held = crate::interact::hand::held_mut(c, ctx.hand);
        if held.item == ctx.item.item {
            held.shrink(1);
        }
    }
    IResult::SUCCESS
}

/// `BlockItem.updateBlockStateFromTag(pos, level, itemStack, placedState)`
fn update_block_state_from_tag(c: &mut Client, pos: BlockPos, stack: &ItemStack, placed_state: u16) -> u16 {
    let t = Table::get(c.v);
    let Some(golem_item::Value::BlockState(props)) = stack.get(Kind::BlockState, c.v) else { return placed_state };
    if props.is_empty() {
        return placed_state;
    }
    // BlockItemStateProperties.apply: setValue for each property the block has and the value parses
    let props = props.clone();
    let mut modified = placed_state;
    for (name, value) in props.iter() {
        if t.has_prop(modified, name) {
            modified = t.with(modified, name, value);
        }
    }
    if modified != placed_state {
        level::set_block(c, pos, modified, 2);
    }
    modified
}

/// `BlockItem.getPlacementState(context)` (the `BlockItem` version)
pub fn block_item_get_placement_state(lv: &Lv, item: i32, ctx: &PlaceCtx) -> Option<u16> {
    let block = lv.t.d.item(item as u32).block?;
    let state = blocks::get_state_for_placement(lv, block, ctx)?;
    if items::can_place(lv, item, ctx, state) {
        Some(state)
    } else {
        None
    }
}

/// `BlockItem.canPlace(context, stateForPlacement)` (the `BlockItem` version)
pub fn block_item_can_place(lv: &Lv, item: i32, ctx: &PlaceCtx, state: u16) -> bool {
    (!items::must_survive(lv, item) || blocks::can_survive(lv, state, ctx.clicked_pos())) && is_unobstructed(lv, state, ctx.clicked_pos())
}

/// `BlockItem.placeBlock(context, placementState)`: `level.setBlock(clickedPos, state, 11)`
pub(crate) fn block_item_place_block(c: &mut Client, ctx: &PlaceCtx, state: u16) -> bool {
    level::set_block(c, ctx.clicked_pos(), state, 11)
}
