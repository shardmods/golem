//! Blocks that open a menu: on the client `useWithoutItem` only answers SUCCESS (the server
//! opens the menu). Worked examples of the simplest kind of class entry.

use super::{BlockClass, Lv, UseHit};
use crate::client::Client;
use crate::interact::place::PlaceCtx;
use crate::interact::result::IResult;

pub(super) const CLASSES: &[BlockClass] = &[
    // CraftingTableBlock.useWithoutItem: `if (!level.isClientSide()) openMenu; return SUCCESS`
    BlockClass { name: "CraftingTableBlock", use_without_item: Some(success), ..BlockClass::EMPTY },
    // AbstractFurnaceBlock (furnace, smoker, blast furnace)
    BlockClass {
        name: "AbstractFurnaceBlock",
        get_state_for_placement: Some(facing_horizontal_opposite),
        use_without_item: Some(success),
        ..BlockClass::EMPTY
    },
    // BarrelBlock
    BlockClass {
        name: "BarrelBlock",
        get_state_for_placement: Some(facing_nearest_looking_opposite),
        use_without_item: Some(success),
        ..BlockClass::EMPTY
    },
];

/// `useWithoutItem` that does its work only on the server and returns `InteractionResult.SUCCESS`.
pub(super) fn success(_c: &mut Client, _state: u16, _hit: &UseHit) -> IResult {
    IResult::SUCCESS
}

/// `defaultBlockState().setValue(FACING, context.getHorizontalDirection().getOpposite())`
/// (AbstractFurnaceBlock, and many more).
pub(super) fn facing_horizontal_opposite(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    Some(lv.t.with_dir(lv.t.default_state(block), "facing", ctx.horizontal_direction().opposite()))
}

/// `defaultBlockState().setValue(FACING, context.getNearestLookingDirection().getOpposite())`
/// (BarrelBlock).
pub(super) fn facing_nearest_looking_opposite(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    Some(lv.t.with_dir(lv.t.default_state(block), "facing", ctx.nearest_looking_direction().opposite()))
}
