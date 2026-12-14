//! `StairBlock` (ref/src/26.2/net/minecraft/world/level/block/StairBlock.java).

use super::{BlockClass, Lv};
use crate::interact::place::PlaceCtx;
use golem_math::{BlockPos, Direction};

pub(super) const CLASSES: &[BlockClass] = &[BlockClass {
    name: "StairBlock",
    get_state_for_placement: Some(get_state_for_placement),
    update_shape: Some(update_shape),
    ..BlockClass::EMPTY
}];

/// `StairBlock.getStateForPlacement(context)`
fn get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let clicked_face = ctx.clicked_face();
    let pos = ctx.clicked_pos();
    let mut state = t.with_dir(t.default_state(block), "facing", ctx.horizontal_direction());
    let half = if clicked_face != Direction::Down && (clicked_face == Direction::Up || !(ctx.click_location().y - pos.y as f64 > 0.5)) { "bottom" } else { "top" };
    state = t.with(state, "half", half);
    state = t.with_bool(state, "waterlogged", lv.fluid_is_water(pos));
    Some(t.with(state, "shape", get_stairs_shape(lv, state, pos)))
}

/// `StairBlock.updateShape(...)`
fn update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    // waterlogged: ticks.scheduleTick (server)
    if direction.axis().is_horizontal() {
        lv.t.with(state, "shape", get_stairs_shape(lv, state, pos))
    } else {
        state
    }
}

/// `StairBlock.isStairs(state)`
pub fn is_stairs(lv: &Lv, state: u16) -> bool {
    lv.t.instance_of(state, "StairBlock")
}

/// `StairBlock.getStairsShape(state, level, pos)`
fn get_stairs_shape(lv: &Lv, state: u16, pos: BlockPos) -> &'static str {
    let t = lv.t;
    let facing = t.get_dir(state, "facing");
    let behind_state = lv.get(pos.relative(facing));
    if is_stairs(lv, behind_state) && t.prop(state, "half") == t.prop(behind_state, "half") {
        let behind_facing = t.get_dir(behind_state, "facing");
        if behind_facing.axis() != t.get_dir(state, "facing").axis() && can_take_shape(lv, state, pos, behind_facing.opposite()) {
            if behind_facing == facing.counter_clockwise() {
                return "outer_left";
            }
            return "outer_right";
        }
    }
    let front_state = lv.get(pos.relative(facing.opposite()));
    if is_stairs(lv, front_state) && t.prop(state, "half") == t.prop(front_state, "half") {
        let front_facing = t.get_dir(front_state, "facing");
        if front_facing.axis() != t.get_dir(state, "facing").axis() && can_take_shape(lv, state, pos, front_facing) {
            if front_facing == facing.counter_clockwise() {
                return "inner_left";
            }
            return "inner_right";
        }
    }
    "straight"
}

/// `StairBlock.canTakeShape(state, level, pos, neighbour)`
fn can_take_shape(lv: &Lv, state: u16, pos: BlockPos, neighbour: Direction) -> bool {
    let t = lv.t;
    let neighbor_state = lv.get(pos.relative(neighbour));
    !is_stairs(lv, neighbor_state) || t.prop(neighbor_state, "facing") != t.prop(state, "facing") || t.prop(neighbor_state, "half") != t.prop(state, "half")
}
