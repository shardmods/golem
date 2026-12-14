//! `DoorBlock` (ref/src/26.2/net/minecraft/world/level/block/DoorBlock.java).

use super::{can_be_replaced, can_survive, BlockClass, Lv, UseHit};
use crate::client::Client;
use crate::interact::level;
use crate::interact::place::PlaceCtx;
use crate::interact::result::IResult;
use crate::interact::world::Table;
use golem::data::SupportType;
use golem_math::{BlockPos, Direction};
use golem_proto::item::ItemStack;

pub(super) const CLASSES: &[BlockClass] = &[BlockClass {
    name: "DoorBlock",
    get_state_for_placement: Some(get_state_for_placement),
    can_survive: Some(can_survive_door),
    update_shape: Some(update_shape),
    set_placed_by: Some(set_placed_by),
    use_without_item: Some(use_without_item),
    ..BlockClass::EMPTY
}];

/// `BlockSetType.canOpenByHand()` of a door / trapdoor block: false for the IRON and GOLD sets.
pub fn can_open_by_hand(t: &Table, state: u16) -> bool {
    !matches!(t.d.state_block(state as u32).name, "minecraft:iron_door" | "minecraft:iron_trapdoor")
}

/// `DoorBlock.updateShape(...)`
fn update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, _neighbour_pos: BlockPos, neighbour_state: u16) -> u16 {
    let t = lv.t;
    let half = t.prop(state, "half").unwrap_or("lower");
    let lower = half == "lower";
    if direction.axis() != golem_math::direction::Axis::Y || lower != (direction == Direction::Up) {
        if lower && direction == Direction::Down && !can_survive(lv, state, pos) {
            t.air
        } else {
            state
        }
    } else if t.instance_of(neighbour_state, "DoorBlock") && t.prop(neighbour_state, "half") != Some(half) {
        t.with(neighbour_state, "half", half)
    } else {
        t.air
    }
}

/// `DoorBlock.getStateForPlacement(context)`
fn get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let pos = ctx.clicked_pos();
    if pos.y < lv.max_y() && can_be_replaced(lv, lv.get(pos.above()), ctx) {
        let powered = lv.has_neighbor_signal(pos) || lv.has_neighbor_signal(pos.above());
        let mut s = t.with_dir(t.default_state(block), "facing", ctx.horizontal_direction());
        s = t.with(s, "hinge", get_hinge(lv, ctx));
        s = t.with_bool(s, "powered", powered);
        s = t.with_bool(s, "open", powered);
        Some(t.with(s, "half", "lower"))
    } else {
        None
    }
}

/// `DoorBlock.setPlacedBy`: `level.setBlockAndUpdate(pos.above(), state.setValue(HALF, UPPER))`
fn set_placed_by(c: &mut Client, pos: BlockPos, state: u16, _stack: &ItemStack) {
    let t = Table::get(c.v);
    level::set_block(c, pos.above(), t.with(state, "half", "upper"), 3);
}

/// `DoorBlock.getHinge(context)`
fn get_hinge(lv: &Lv, ctx: &PlaceCtx) -> &'static str {
    let t = lv.t;
    let pos = ctx.clicked_pos();
    let place_direction = ctx.horizontal_direction();
    let above_pos = pos.above();
    let left_direction = place_direction.counter_clockwise();
    let left_pos = pos.relative(left_direction);
    let left_state = lv.get(left_pos);
    let left_above_pos = above_pos.relative(left_direction);
    let left_above_state = lv.get(left_above_pos);
    let right_direction = place_direction.clockwise();
    let right_pos = pos.relative(right_direction);
    let right_state = lv.get(right_pos);
    let right_above_pos = above_pos.relative(right_direction);
    let right_above_state = lv.get(right_above_pos);
    let full = |s: u16| t.flags(s).is_collision_full_block();
    let solid_block_balance = (if full(left_state) { -1 } else { 0 })
        + (if full(left_above_state) { -1 } else { 0 })
        + (if full(right_state) { 1 } else { 0 })
        + (if full(right_above_state) { 1 } else { 0 });
    let door_left = t.instance_of(left_state, "DoorBlock") && t.prop_is(left_state, "half", "lower");
    let door_right = t.instance_of(right_state, "DoorBlock") && t.prop_is(right_state, "half", "lower");
    if (!door_left || door_right) && solid_block_balance <= 0 {
        if (!door_right || door_left) && solid_block_balance >= 0 {
            let step_x = place_direction.step_x();
            let step_z = place_direction.step_z();
            let click_location = ctx.click_location();
            let click_x = click_location.x - pos.x as f64;
            let click_z = click_location.z - pos.z as f64;
            if (step_x >= 0 || !(click_z < 0.5)) && (step_x <= 0 || !(click_z > 0.5)) && (step_z >= 0 || !(click_x > 0.5)) && (step_z <= 0 || !(click_x < 0.5)) {
                "left"
            } else {
                "right"
            }
        } else {
            "left"
        }
    } else {
        "right"
    }
}

/// `DoorBlock.useWithoutItem(state, level, pos, player, hitResult)`
fn use_without_item(c: &mut Client, state: u16, hit: &UseHit) -> IResult {
    let t = Table::get(c.v);
    if !can_open_by_hand(t, state) {
        return IResult::Pass;
    }
    let state = t.cycle(state, "open");
    level::set_block(c, hit.pos, state, 10);
    IResult::SUCCESS
}

/// `DoorBlock.canSurvive(state, level, pos)`
fn can_survive_door(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let below = pos.below();
    let below_state = lv.get(below);
    if lv.t.prop_is(state, "half", "lower") {
        lv.t.face_sturdy(below_state, Direction::Up, SupportType::Full)
    } else {
        lv.t.same_block(below_state, state)
    }
}
