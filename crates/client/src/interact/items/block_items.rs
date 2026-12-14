//! `BlockItem` subclasses that change how placement works
//! (ref/src/26.2/net/minecraft/world/item/*BlockItem.java).

use super::ItemClass;
use crate::client::Client;
use crate::interact::blocks::Lv;
use crate::interact::level;
use crate::interact::place::{self, PlaceCtx};
use crate::interact::world::Table;

pub(super) const CLASSES: &[ItemClass] = &[
    // BlockItem.useOn (interact/place.rs); its other methods are the dispatch defaults
    ItemClass { name: "BlockItem", use_on: Some(block_item_use_on), ..ItemClass::EMPTY },
    ItemClass { name: "DoubleHighBlockItem", place_block: Some(double_high_place_block), ..ItemClass::EMPTY },
];

/// `BlockItem.useOn(context)`
fn block_item_use_on(c: &mut Client, ctx: &super::UseOnCtx) -> crate::interact::result::IResult {
    place::block_item_use_on(c, ctx.hand, &ctx.hit)
}

/// `DoubleHighBlockItem.placeBlock(context, placementState)`
fn double_high_place_block(c: &mut Client, _item: i32, ctx: &PlaceCtx, state: u16) -> bool {
    let t = Table::get(c.v);
    let above = ctx.clicked_pos().above();
    let Some(lv) = Lv::new(c) else { return false };
    let above_state = if lv.is_water_at(above) { t.default_of("minecraft:water") } else { t.air };
    level::set_block(c, above, above_state, 27);
    place::block_item_place_block(c, ctx, state)
}
