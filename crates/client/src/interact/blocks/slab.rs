//! `SlabBlock` (ref/src/26.2/net/minecraft/world/level/block/SlabBlock.java).

use super::{item_is_block_item, BlockClass, Lv};
use crate::interact::place::PlaceCtx;
use golem_math::Direction;

pub(super) const CLASSES: &[BlockClass] = &[BlockClass {
    name: "SlabBlock",
    get_state_for_placement: Some(get_state_for_placement),
    can_be_replaced: Some(can_be_replaced),
    // updateShape: schedules a water tick when waterlogged, then super (no state change)
    ..BlockClass::EMPTY
}];

/// `SlabBlock.getStateForPlacement(context)`
fn get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let pos = ctx.clicked_pos();
    let replaced_block_state = lv.get(pos);
    if t.block_of(replaced_block_state) == block {
        return Some(t.with_bool(t.with(replaced_block_state, "type", "double"), "waterlogged", false));
    }
    let result = t.with_bool(t.with(t.default_state(block), "type", "bottom"), "waterlogged", lv.fluid_is_water(pos));
    let clicked_face = ctx.clicked_face();
    if clicked_face != Direction::Down && (clicked_face == Direction::Up || !(ctx.click_location().y - pos.y as f64 > 0.5)) {
        Some(result)
    } else {
        Some(t.with(result, "type", "top"))
    }
}

/// `SlabBlock.canBeReplaced(state, context)`
fn can_be_replaced(lv: &Lv, state: u16, ctx: &PlaceCtx) -> bool {
    let t = lv.t;
    let ty = t.prop(state, "type").unwrap_or("bottom");
    if ty == "double" || !item_is_block_item(t, &ctx.item, t.block_of(state)) {
        false
    } else if ctx.replacing_clicked_on_block() {
        let above = ctx.click_location().y - ctx.clicked_pos().y as f64 > 0.5;
        let clicked_face = ctx.clicked_face();
        if ty == "bottom" {
            clicked_face == Direction::Up || above && clicked_face.axis().is_horizontal()
        } else {
            clicked_face == Direction::Down || !above && clicked_face.axis().is_horizontal()
        }
    } else {
        true
    }
}
