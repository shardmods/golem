//! Tools and block-using items (ref/src/26.2/net/minecraft/world/item/{Shovel,Axe,Hoe,Shears,
//! Honeycomb,FlintAndSteel,FireCharge,BoneMeal,Brush,DebugStick,Potion}Item.java), with the
//! static helpers they call (`HoneycombItem.WAXABLES`, `WeatheringCopper`, `FireBlock`, ...).

use super::{ItemClass, UseOnCtx};
use crate::client::Client;
use crate::interact::blocks::{self, Lv, UseHit};
use crate::interact::hand::Hand;
use crate::interact::place::PlaceCtx;
use crate::interact::level;
use crate::interact::pick::{self, Hit};
use crate::interact::result::IResult;
use crate::interact::world::Table;
use golem::data::SupportType;
use golem_item::{Kind, Value};
use golem_math::{Axis, BlockPos, Direction};
use golem_proto::item::ItemStack;
use golem_proto::Version;
use std::collections::HashMap;
use std::sync::OnceLock;

pub(super) const CLASSES: &[ItemClass] = &[
    ItemClass { name: "ShovelItem", use_on: Some(shovel_use_on), ..ItemClass::EMPTY },
    ItemClass { name: "AxeItem", use_on: Some(axe_use_on), ..ItemClass::EMPTY },
    ItemClass { name: "HoeItem", use_on: Some(hoe_use_on), ..ItemClass::EMPTY },
    ItemClass { name: "ShearsItem", use_on: Some(shears_use_on), ..ItemClass::EMPTY },
    ItemClass { name: "HoneycombItem", use_on: Some(honeycomb_use_on), ..ItemClass::EMPTY },
    ItemClass { name: "FlintAndSteelItem", use_on: Some(flint_and_steel_use_on), ..ItemClass::EMPTY },
    ItemClass { name: "FireChargeItem", use_on: Some(fire_charge_use_on), ..ItemClass::EMPTY },
    ItemClass { name: "BoneMealItem", use_on: Some(bone_meal_use_on), ..ItemClass::EMPTY },
    ItemClass { name: "BrushItem", use_on: Some(brush_use_on), get_use_duration: Some(brush_get_use_duration), on_use_tick: Some(brush_on_use_tick), ..ItemClass::EMPTY },
    ItemClass { name: "DebugStickItem", use_on: Some(debug_stick_use_on), ..ItemClass::EMPTY },
    ItemClass { name: "PotionItem", use_on: Some(potion_use_on), ..ItemClass::EMPTY },
];

/// `AxeItem.STRIPPABLES` entries that 26.3 adds (poplar, `BlockTransformers.axeStrippables`).
const POPLAR_STRIPPABLES: &[(&str, &str)] = &[("minecraft:poplar_wood", "minecraft:stripped_poplar_wood"), ("minecraft:poplar_log", "minecraft:stripped_poplar_log")];

/// `ShovelItem.FLATTENABLES` keys (the values are `DIRT_PATH`, not needed for the client check).
const FLATTENABLES: &[&str] = &[
    "minecraft:grass_block",
    "minecraft:dirt",
    "minecraft:podzol",
    "minecraft:coarse_dirt",
    "minecraft:mycelium",
    "minecraft:rooted_dirt",
];

/// `AxeItem.STRIPPABLES` (block → stripped block).
const STRIPPABLES: &[(&str, &str)] = &[
    ("minecraft:oak_wood", "minecraft:stripped_oak_wood"),
    ("minecraft:oak_log", "minecraft:stripped_oak_log"),
    ("minecraft:dark_oak_wood", "minecraft:stripped_dark_oak_wood"),
    ("minecraft:dark_oak_log", "minecraft:stripped_dark_oak_log"),
    ("minecraft:pale_oak_wood", "minecraft:stripped_pale_oak_wood"),
    ("minecraft:pale_oak_log", "minecraft:stripped_pale_oak_log"),
    ("minecraft:acacia_wood", "minecraft:stripped_acacia_wood"),
    ("minecraft:acacia_log", "minecraft:stripped_acacia_log"),
    ("minecraft:cherry_wood", "minecraft:stripped_cherry_wood"),
    ("minecraft:cherry_log", "minecraft:stripped_cherry_log"),
    ("minecraft:birch_wood", "minecraft:stripped_birch_wood"),
    ("minecraft:birch_log", "minecraft:stripped_birch_log"),
    ("minecraft:jungle_wood", "minecraft:stripped_jungle_wood"),
    ("minecraft:jungle_log", "minecraft:stripped_jungle_log"),
    ("minecraft:spruce_wood", "minecraft:stripped_spruce_wood"),
    ("minecraft:spruce_log", "minecraft:stripped_spruce_log"),
    ("minecraft:warped_stem", "minecraft:stripped_warped_stem"),
    ("minecraft:warped_hyphae", "minecraft:stripped_warped_hyphae"),
    ("minecraft:crimson_stem", "minecraft:stripped_crimson_stem"),
    ("minecraft:crimson_hyphae", "minecraft:stripped_crimson_hyphae"),
    ("minecraft:mangrove_wood", "minecraft:stripped_mangrove_wood"),
    ("minecraft:mangrove_log", "minecraft:stripped_mangrove_log"),
    ("minecraft:bamboo_block", "minecraft:stripped_bamboo_block"),
];

/// `HoeItem.TILLABLES` keys whose predicate is `HoeItem::onlyIfAirAbove`.
const TILLABLE_IF_AIR_ABOVE: &[&str] = &["minecraft:grass_block", "minecraft:dirt_path", "minecraft:dirt", "minecraft:coarse_dirt"];

/// The 15 `WeatheringCopperCollection`s that can be waxed and weather (`WeatheringCopper.NEXT_BY_BLOCK`,
/// `HoneycombItem.WAXABLES`): the unwaxed block names without the weathering prefix.
const COPPER_BASES: &[&str] = &[
    "copper_block",
    "cut_copper",
    "chiseled_copper",
    "cut_copper_slab",
    "cut_copper_stairs",
    "copper_door",
    "copper_trapdoor",
    "copper_bars",
    "copper_grate",
    "copper_bulb",
    "copper_lantern",
    "copper_chest",
    "copper_golem_statue",
    "lightning_rod",
    "copper_chain",
];
/// `WeatheringCopperCollection.PREFIXES` (weathering and waxed).
const WEATHER_PREFIXES: &[&str] = &["", "exposed_", "weathered_", "oxidized_"];
const WAXED_PREFIXES: &[&str] = &["waxed_", "waxed_exposed_", "waxed_weathered_", "waxed_oxidized_"];


/// `BlockBehaviour` name of a block state: `state.getBlock()` as its registry name.
fn block_name(t: &Table, state: u16) -> &'static str {
    t.d.state_block(state as u32).name
}

/// `WeatheringCopper.NEXT_BY_BLOCK` (weathering stage i → i+1) and `HoneycombItem.WAXABLES`
/// (unwaxed → waxed), one row per collection: `[unwaxed stages; 4]`, `[waxed stages; 4]`.
fn copper_collections(t: &Table) -> Vec<([u32; 4], [u32; 4])> {
    let mut out = Vec::new();
    for base in COPPER_BASES {
        let mut stages = [0u32; 4];
        let mut waxed = [0u32; 4];
        let mut ok = true;
        for i in 0..4 {
            match (t.block_id(&copper_stage_name(WEATHER_PREFIXES[i], base)), t.block_id(&copper_stage_name(WAXED_PREFIXES[i], base))) {
                (Some(s), Some(w)) => {
                    stages[i] = s;
                    waxed[i] = w;
                }
                _ => ok = false,
            }
        }
        if ok {
            out.push((stages, waxed));
        }
    }
    out
}

/// Registry name of a copper collection member: `copper_block` weathers to `exposed_copper`, ...
fn copper_stage_name(prefix: &str, base: &str) -> String {
    match (base, prefix) {
        ("copper_block", "" | "waxed_") => format!("minecraft:{}copper_block", prefix),
        ("copper_block", p) => format!("minecraft:{}copper", p),
        _ => format!("minecraft:{}{}", prefix, base),
    }
}

/// `HoneycombItem.WAXABLES.get().get(block)` (None when the block cannot be waxed).
fn waxed_block_of(t: &Table, block: u32) -> Option<u32> {
    copper_collections(t).iter().find_map(|(stages, waxed)| stages.iter().position(|&s| s == block).map(|i| waxed[i]))
}

/// `HoneycombItem.WAX_OFF_BY_BLOCK.get().get(block)`
fn wax_off_block_of(t: &Table, block: u32) -> Option<u32> {
    copper_collections(t).iter().find_map(|(stages, waxed)| waxed.iter().position(|&w| w == block).map(|i| stages[i]))
}

/// `WeatheringCopper.PREVIOUS_BY_BLOCK.get(block)`: the stage before an exposed/weathered/oxidized block.
fn previous_copper_block_of(t: &Table, block: u32) -> Option<u32> {
    copper_collections(t).iter().find_map(|(stages, _)| {
        let i = stages.iter().position(|&s| s == block)?;
        if i == 0 { None } else { Some(stages[i - 1]) }
    })
}

/// `Block.withPropertiesOf(source)`: the target's default state with every property the target
/// shares with `source` copied over.
fn with_properties_of(t: &Table, target: u32, source: u16) -> u16 {
    let mut result = t.default_state(target);
    for p in t.d.block_props(t.d.state_block(source as u32)) {
        if t.has_prop(result, p.name) {
            if let Some(v) = t.prop(source, p.name) {
                result = t.with(result, p.name, v);
            }
        }
    }
    result
}

/// `ShovelItem.useOn(context)` (client side: the flatten and the campfire dowse return SUCCESS;
/// the block change itself is the server's, `if (!level.isClientSide())`).
fn shovel_use_on(c: &mut Client, ctx: &UseOnCtx) -> IResult {
    let Some(lv) = Lv::new(c) else { return IResult::Pass };
    let pos = ctx.hit.pos;
    let block_state = lv.get(pos);
    if ctx.hit.direction == Direction::Down {
        return IResult::Pass;
    }
    // newState = FLATTENABLES.get(block); newState != null && level.getBlockState(pos.above()).isAir()
    let flattens = FLATTENABLES.contains(&block_name(lv.t, block_state)) && lv.t.is_air(lv.get(pos.above()));
    // else if (blockState.getBlock() instanceof CampfireBlock && blockState.getValue(LIT)); the
    // dowse (particles only on the client) and setValue(LIT, false) are for the server to apply
    let dowsing = lv.t.instance_of(block_state, "CampfireBlock") && lv.t.get_bool(block_state, "lit");
    if flattens || dowsing {
        IResult::SUCCESS
    } else {
        IResult::Pass
    }
}

/// `AxeItem.playerHasBlockingItemUseIntent(context)`
fn axe_player_has_blocking_item_use_intent(c: &Client, ctx: &UseOnCtx) -> bool {
    let Some(pl) = c.play.as_ref() else { return false };
    ctx.hand == Hand::Main && crate::interact::hand::held(c, Hand::Off).has(Kind::BlocksAttacks, c.v) && !pl.player.is_shift_key_down()
}

/// `AxeItem.evaluateNewBlockState(level, pos, player, oldState)`: strip, then scrape, then wax off.
fn axe_evaluate_new_block_state(lv: &Lv, old: u16) -> Option<u16> {
    let t = lv.t;
    let old_block = block_name(t, old);
    if let Some(&(_, stripped)) = STRIPPABLES.iter().find(|(from, _)| *from == old_block) {
        // block.defaultBlockState().setValue(AXIS, state.getValue(AXIS))
        let id = t.block_id(stripped)?;
        let mut s = t.default_state(id);
        if let Some(axis) = t.prop(old, "axis") {
            s = t.with(s, "axis", axis);
        }
        return Some(s);
    }
    // WeatheringCopper.getPrevious(oldState) = previous.withPropertiesOf(oldState)
    if let Some(prev) = previous_copper_block_of(t, t.block_of(old)) {
        return Some(with_properties_of(t, prev, old));
    }
    // HoneycombItem.WAX_OFF_BY_BLOCK: block.withPropertiesOf(oldState)
    if let Some(off) = wax_off_block_of(t, t.block_of(old)) {
        return Some(with_properties_of(t, off, old));
    }
    None
}

/// `AxeItem.useOn(context)`
fn axe_use_on(c: &mut Client, ctx: &UseOnCtx) -> IResult {
    if axe_player_has_blocking_item_use_intent(c, ctx) {
        return IResult::Pass;
    }
    let pos = ctx.hit.pos;
    let new_block = {
        let Some(lv) = Lv::new(c) else { return IResult::Pass };
        axe_evaluate_new_block_state(&lv, lv.get(pos))
    };
    let Some(new_block) = new_block else { return IResult::Pass };
    // level.setBlock(pos, newBlock, 11): the client changes the block (the damage is server side)
    level::set_block(c, pos, new_block, 11);
    IResult::SUCCESS
}

/// `HoeItem.onlyIfAirAbove(context)`
fn hoe_only_if_air_above(lv: &Lv, ctx: &UseOnCtx) -> bool {
    ctx.hit.direction != Direction::Down && lv.t.is_air(lv.get(ctx.hit.pos.above()))
}

/// `HoeItem.useOn(context)`: the predicate decides SUCCESS or PASS; the till itself is server side.
fn hoe_use_on(c: &mut Client, ctx: &UseOnCtx) -> IResult {
    let Some(lv) = Lv::new(c) else { return IResult::Pass };
    let name = block_name(lv.t, lv.get(ctx.hit.pos));
    let predicate = if TILLABLE_IF_AIR_ABOVE.contains(&name) {
        hoe_only_if_air_above(&lv, ctx)
    } else if name == "minecraft:rooted_dirt" {
        // (context -> true)
        true
    } else {
        return IResult::Pass;
    };
    if predicate {
        IResult::SUCCESS
    } else {
        IResult::Pass
    }
}

/// `GrowingPlantHeadBlock.isMaxAge(state)`: `state.getValue(AGE) == 25`
fn growing_plant_is_max_age(t: &Table, state: u16) -> bool {
    t.get_int(state, "age") == 25
}

/// `ShearsItem.useOn(context)`: grows a growing plant head to its max age (the client sets the
/// block itself: `setBlockAndUpdate`), else `super.useOn` = PASS.
fn shears_use_on(c: &mut Client, ctx: &UseOnCtx) -> IResult {
    let pos = ctx.hit.pos;
    let new_state = {
        let Some(lv) = Lv::new(c) else { return IResult::Pass };
        let state = lv.get(pos);
        if lv.t.instance_of(state, "GrowingPlantHeadBlock") && !growing_plant_is_max_age(lv.t, state) {
            // plantBlock.getMaxAgeState(state) = state.setValue(AGE, 25)
            Some(lv.t.with(state, "age", "25"))
        } else {
            None
        }
    };
    match new_state {
        Some(s) => {
            level::set_block(c, pos, s, 3);
            IResult::SUCCESS
        }
        None => IResult::Pass,
    }
}

/// `HoneycombItem.useOn(context)`: waxes the block (the client shrinks the stack and sets the block).
fn honeycomb_use_on(c: &mut Client, ctx: &UseOnCtx) -> IResult {
    let pos = ctx.hit.pos;
    let waxed = {
        let Some(lv) = Lv::new(c) else { return IResult::Pass };
        let old = lv.get(pos);
        // getWaxed(oldState): WAXABLES.get(block).withPropertiesOf(oldState)
        waxed_block_of(lv.t, lv.t.block_of(old)).map(|b| with_properties_of(lv.t, b, old))
    };
    let Some(waxed) = waxed else { return IResult::Pass };
    // itemInHand.shrink(1); the chest neighbour events are server side
    crate::interact::hand::held_mut(c, ctx.hand).shrink(1);
    level::set_block(c, pos, waxed, 11);
    IResult::SUCCESS
}

/// `CampfireBlock.canLight(state)`
fn campfire_can_light(lv: &Lv, state: u16) -> bool {
    lv.in_tag(state, "campfires") && lv.t.has_prop(state, "waterlogged") && lv.t.has_prop(state, "lit") && !lv.t.get_bool(state, "waterlogged") && !lv.t.get_bool(state, "lit")
}

/// `CandleBlock.canLight(state)`
fn candle_can_light(lv: &Lv, state: u16) -> bool {
    lv.in_tag(state, "candles") && lv.t.has_prop(state, "lit") && lv.t.has_prop(state, "waterlogged") && !lv.t.get_bool(state, "lit") && !lv.t.get_bool(state, "waterlogged")
}

/// `CandleCakeBlock.canLight(state)`
fn candle_cake_can_light(lv: &Lv, state: u16) -> bool {
    lv.in_tag(state, "candle_cakes") && lv.t.has_prop(state, "lit") && !lv.t.get_bool(state, "lit")
}

/// `BaseFireBlock.getState(level, pos)` (blocks/terrain.rs, with FireBlock's flammability table
/// from the game)
fn base_fire_get_state(lv: &Lv, pos: BlockPos) -> u16 {
    crate::interact::blocks::terrain::base_fire_get_state(lv, pos)
}

/// `pos.relative(direction, n)`
fn portal_rel(pos: BlockPos, direction: Direction, n: i32) -> BlockPos {
    BlockPos::new(pos.x + direction.step_x() * n, pos.y + direction.step_y() * n, pos.z + direction.step_z() * n)
}

/// `PortalShape.FRAME`: obsidian (26.3: `#nether_portal_frame`).
fn portal_frame(lv: &Lv, state: u16) -> bool {
    if lv.v() >= Version::V26_3 {
        lv.in_tag(state, "nether_portal_frame")
    } else {
        lv.t.is_block(state, "minecraft:obsidian")
    }
}

/// `BaseFireBlock.isPortal(level, pos, forwardDirection)`: in the overworld or the nether, next to a
/// frame block, an empty portal frame around `pos` (`PortalShape.findEmptyPortalShape`). 26.3 returns
/// at the first frame neighbour with the same search, so the result is the same.
fn base_fire_is_portal(lv: &Lv, pos: BlockPos, forward: Direction) -> bool {
    // inPortalDimension: level.dimension() == OVERWORLD || NETHER
    let dim = lv.c.interact.dimension.as_str();
    if dim != "minecraft:overworld" && dim != "minecraft:the_nether" {
        return false;
    }
    if !Direction::VALUES.iter().any(|&face| portal_frame(lv, lv.get(pos.relative(face)))) {
        return false;
    }
    // forwardDirection is the context's horizontal direction, so always horizontal here
    // (the vertical branch draws Direction.Plane.HORIZONTAL.getRandomAxis(level.random))
    let preferred = forward.counter_clockwise().axis();
    portal_find_empty_shape(lv, pos, preferred)
}

/// `PortalShape.findEmptyPortalShape(level, pos, preferredAxis).isPresent()`: the preferred axis,
/// then the other one (`shape.isValid() && shape.numPortalBlocks == 0`).
fn portal_find_empty_shape(lv: &Lv, pos: BlockPos, preferred: Axis) -> bool {
    let ok = |axis| portal_any_shape(lv, pos, axis).is_some_and(|(width, height, portals)| (2..=21).contains(&width) && (3..=21).contains(&height) && portals == 0);
    ok(preferred) || ok(if preferred == Axis::X { Axis::Z } else { Axis::X })
}

/// `PortalShape.isEmpty(state)`: air, `#fire` or a nether portal.
fn portal_is_empty(lv: &Lv, state: u16) -> bool {
    lv.t.is_air(state) || lv.in_tag(state, "fire") || lv.t.is_block(state, "minecraft:nether_portal")
}

/// `PortalShape.findAnyShape(level, pos, axis)` as (width, height, numPortalBlocks); None when no
/// bottom-left corner was found (a shape of width 0).
fn portal_any_shape(lv: &Lv, pos: BlockPos, axis: Axis) -> Option<(i32, i32, i32)> {
    let right = if axis == Axis::X { Direction::West } else { Direction::South };
    // calculateBottomLeft
    let min_y = lv.level.min_y.max(pos.y - 21);
    let mut p = pos;
    while p.y > min_y && portal_is_empty(lv, lv.get(p.below())) {
        p = p.below();
    }
    let left = right.opposite();
    let edge = portal_distance_until_edge_above_frame(lv, p, left) - 1;
    if edge < 0 {
        return None;
    }
    let bottom_left = portal_rel(p, left, edge);
    // calculateWidth
    let w = portal_distance_until_edge_above_frame(lv, bottom_left, right);
    let width = if (2..=21).contains(&w) { w } else { 0 };
    if width == 0 {
        return Some((0, 0, 0));
    }
    // calculateHeight
    let mut portals = 0;
    let h = portal_distance_until_top(lv, bottom_left, right, width, &mut portals);
    let height = if (3..=21).contains(&h) && portal_has_top_frame(lv, bottom_left, right, width, h) { h } else { 0 };
    Some((width, height, portals))
}

/// `PortalShape.getDistanceUntilEdgeAboveFrame(level, pos, direction)`
fn portal_distance_until_edge_above_frame(lv: &Lv, pos: BlockPos, direction: Direction) -> i32 {
    for width in 0..=21 {
        let p = portal_rel(pos, direction, width);
        let state = lv.get(p);
        if !portal_is_empty(lv, state) {
            if portal_frame(lv, state) {
                return width;
            }
            break;
        }
        if !portal_frame(lv, lv.get(p.below())) {
            break;
        }
    }
    0
}

/// `PortalShape.getDistanceUntilTop(...)`
fn portal_distance_until_top(lv: &Lv, bottom_left: BlockPos, right: Direction, width: i32, portals: &mut i32) -> i32 {
    for height in 0..21 {
        let row = bottom_left.above_n(height);
        if !portal_frame(lv, lv.get(portal_rel(row, right, -1))) {
            return height;
        }
        if !portal_frame(lv, lv.get(portal_rel(row, right, width))) {
            return height;
        }
        for i in 0..width {
            let state = lv.get(portal_rel(row, right, i));
            if !portal_is_empty(lv, state) {
                return height;
            }
            if lv.t.is_block(state, "minecraft:nether_portal") {
                *portals += 1;
            }
        }
    }
    21
}

/// `PortalShape.hasTopFrame(...)`
fn portal_has_top_frame(lv: &Lv, bottom_left: BlockPos, right: Direction, width: i32, height: i32) -> bool {
    (0..width).all(|i| portal_frame(lv, lv.get(portal_rel(bottom_left.above_n(height), right, i))))
}

/// `BaseFireBlock.canBePlacedAt(level, pos, forwardDirection)`
fn base_fire_can_be_placed_at(lv: &Lv, pos: BlockPos, forward: Direction) -> bool {
    if !lv.t.is_air(lv.get(pos)) {
        return false;
    }
    // getState(level, pos).canSurvive(level, pos): FireBlock / SoulFireBlock.canSurvive
    crate::interact::blocks::can_survive(lv, base_fire_get_state(lv, pos), pos) || base_fire_is_portal(lv, pos, forward)
}

/// `FlintAndSteelItem.useOn(context)`
fn flint_and_steel_use_on(c: &mut Client, ctx: &UseOnCtx) -> IResult {
    let pos = ctx.hit.pos;
    enum Step {
        Fire(BlockPos, u16),
        Fail,
        Lit(u16),
    }
    let step = {
        let Some(lv) = Lv::new(c) else { return IResult::Pass };
        let state = lv.get(pos);
        if !campfire_can_light(&lv, state) && !candle_can_light(&lv, state) && !candle_cake_can_light(&lv, state) {
            let rel = pos.relative(ctx.hit.direction);
            let forward = PlaceCtx::new(&lv, ctx.hand, c_item(&lv, ctx.hand), ctx.hit).horizontal_direction();
            if base_fire_can_be_placed_at(&lv, rel, forward) {
                Step::Fire(rel, base_fire_get_state(&lv, rel))
            } else {
                Step::Fail
            }
        } else {
            Step::Lit(lv.t.with_bool(state, "lit", true))
        }
    };
    match step {
        Step::Fire(rel, fire) => {
            level::set_block(c, rel, fire, 11);
            IResult::SUCCESS
        }
        Step::Fail => IResult::Fail,
        Step::Lit(lit) => {
            level::set_block(c, pos, lit, 11);
            IResult::SUCCESS
        }
    }
}

/// `context.getItemInHand()` for the hand of a use.
fn c_item(lv: &Lv, hand: Hand) -> ItemStack {
    crate::interact::hand::held(lv.c, hand).clone()
}

/// `FireChargeItem.useOn(context)`: like flint and steel without the damage, and always uses the
/// held stack (`shrink(1)`) when something was lit.
fn fire_charge_use_on(c: &mut Client, ctx: &UseOnCtx) -> IResult {
    let pos = ctx.hit.pos;
    enum Step {
        Fire(BlockPos, u16),
        Fail,
        Lit(u16),
    }
    let step = {
        let Some(lv) = Lv::new(c) else { return IResult::Pass };
        let state = lv.get(pos);
        if !campfire_can_light(&lv, state) && !candle_can_light(&lv, state) && !candle_cake_can_light(&lv, state) {
            let rel = pos.relative(ctx.hit.direction);
            let forward = PlaceCtx::new(&lv, ctx.hand, c_item(&lv, ctx.hand), ctx.hit).horizontal_direction();
            if base_fire_can_be_placed_at(&lv, rel, forward) {
                Step::Fire(rel, base_fire_get_state(&lv, rel))
            } else {
                Step::Fail
            }
        } else {
            Step::Lit(lv.t.with_bool(state, "lit", true))
        }
    };
    match step {
        Step::Fire(rel, fire) => {
            level::set_block(c, rel, fire, 3);
            crate::interact::hand::held_mut(c, ctx.hand).shrink(1);
            IResult::SUCCESS
        }
        Step::Fail => IResult::Fail,
        Step::Lit(lit) => {
            level::set_block(c, pos, lit, 3);
            crate::interact::hand::held_mut(c, ctx.hand).shrink(1);
            IResult::SUCCESS
        }
    }
}

/// `BoneMealItem.growCrop(itemStack, level, pos)` on the client: the check only; the growth
/// (`performBonemeal`) and the stack shrink happen in `ServerLevel` only.
fn bone_meal_grow_crop(lv: &Lv, pos: BlockPos) -> bool {
    // `state.getBlock() instanceof BonemealableBlock block && block.isValidBonemealTarget(level, pos, state)`
    // (26.3 passes BonemealSource.INTERACTION, which no override reads)
    let state = lv.get(pos);
    blocks::is_bonemealable(lv, state) && blocks::is_valid_bonemeal_target(lv, state, pos)
}

/// `BoneMealItem.growWaterPlant(itemStack, level, pos, clickedFace)` on the client: true when the
/// position holds a full water source (no seagrass is placed client side).
fn bone_meal_grow_water_plant(lv: &Lv, pos: BlockPos) -> bool {
    let state = lv.get(pos);
    lv.t.is_block(state, "minecraft:water") && lv.t.fluid(state).amount == 8
}

/// `BoneMealItem.useOn(context)`
fn bone_meal_use_on(c: &mut Client, ctx: &UseOnCtx) -> IResult {
    let pos = ctx.hit.pos;
    let relative = pos.relative(ctx.hit.direction);
    let Some(lv) = Lv::new(c) else { return IResult::Pass };
    if bone_meal_grow_crop(&lv, pos) {
        // client: SUCCESS (SUCCESS_SERVER is for the server's vibration and levelEvent);
        // 26.1.2 answered PASS on the client
        return if c.v == golem_proto::Version::V26_1 { IResult::Pass } else { IResult::SUCCESS };
    }
    let solid_block_face = lv.face_sturdy(pos, ctx.hit.direction, SupportType::Full);
    if solid_block_face && bone_meal_grow_water_plant(&lv, relative) {
        IResult::SUCCESS
    } else {
        IResult::Pass
    }
}

/// `BrushItem.calculateHitResult(player)` type is BLOCK: the crosshair ray hits a block first.
fn brush_hits_block(c: &mut Client) -> bool {
    // calculateHitResult: ProjectileUtil.getHitResultOnViewVector(player, CAN_BE_PICKED, player.blockInteractionRange())
    let range = c.play.as_ref().map(|p| p.player.attributes().instance(golem_sim::Attribute::BlockInteractionRange).clone().value()).unwrap_or(4.5);
    pick::hit_on_view_vector_is_block(c, range)
}

/// `BrushItem.useOn(context)`: starts the brush (`player.startUsingItem`) when aimed at a block.
fn brush_use_on(c: &mut Client, ctx: &UseOnCtx) -> IResult {
    if brush_hits_block(c) {
        super::start_using_item(c, ctx.hand);
    }
    IResult::CONSUME
}

/// `BrushItem.onUseTick(level, entity, itemStack, ticksRemaining)`: while the view ray still hits
/// a block the brushing (particles, sound, `BrushableBlockEntity.brush`) is client effects or
/// server state; otherwise `livingEntity.releaseUsingItem()` (no packet).
fn brush_on_use_tick(c: &mut Client, _hand: Hand, ticks_remaining: i32) {
    if ticks_remaining >= 0 && brush_hits_block(c) {
        return;
    }
    super::release_using_item(c);
}

/// `BrushItem.getUseDuration(itemStack, user)`
fn brush_get_use_duration(_stack: &ItemStack, _v: Version) -> i32 {
    200
}

/// `DebugStickItem.useOn(context)`: the handling is `if (player instanceof ServerPlayer)` only.
fn debug_stick_use_on(_c: &mut Client, _ctx: &UseOnCtx) -> IResult {
    IResult::SUCCESS
}

/// `player.getInventory().add(stack)` (golem-menu's `Inventory.add`); what does not fit would be
/// dropped (`player.drop`), which is server side.
fn inventory_add(c: &mut Client, mut stack: ItemStack) {
    crate::interact::hand::inventory_add(c, &mut stack);
}

/// `player.getInventory().contains(stack)`
fn inventory_contains(c: &Client, stack: &ItemStack) -> bool {
    crate::interact::hand::inventory(c).is_some_and(|i| i.contains(stack))
}

/// `ItemUtils.createFilledResult(itemStack, player, newItemStack, true)`
fn create_filled_result(c: &mut Client, stack: &ItemStack, new_stack: ItemStack) -> ItemStack {
    if super::has_infinite_materials(c) {
        if !inventory_contains(c, &new_stack) {
            inventory_add(c, new_stack);
        }
        return stack.clone();
    }
    // itemStack.consume(1, player): shrinks the stack (not in creative)
    let mut remaining = stack.clone();
    remaining.shrink(1);
    if remaining.is_empty() {
        return new_stack;
    }
    inventory_add(c, new_stack);
    remaining
}

/// `PotionItem.useOn(context)`: a water potion on a `convertable_to_mud` block (not from below)
/// turns it into mud and the potion into a glass bottle. The mud and the sounds are client side.
fn potion_use_on(c: &mut Client, ctx: &UseOnCtx) -> IResult {
    let pos = ctx.hit.pos;
    let v = c.v;
    let stack = crate::interact::hand::held(c, ctx.hand).clone();
    let water = golem::data::get(v).registry_id("potion", "minecraft:water").map(|id| id as i32);
    // stack.getOrDefault(POTION_CONTENTS, EMPTY).is(Potions.WATER)
    let is_water_potion = match (stack.get(Kind::PotionContents, v), water) {
        (Some(Value::PotionContents(pc)), Some(water)) => pc.potion == Some(water) && pc.custom_effects.is_empty(),
        _ => false,
    };
    let (is_convertable, mud) = {
        let Some(lv) = Lv::new(c) else { return IResult::Pass };
        let state = lv.get(pos);
        (lv.in_tag(state, if v >= Version::V26_3 { "convertible_to_mud" } else { "convertable_to_mud" }), lv.t.default_of("minecraft:mud"))
    };
    if !(ctx.hit.direction != Direction::Down && is_convertable && is_water_potion) {
        return IResult::Pass;
    }
    let bottle_id = golem::data::get(v).item_id("minecraft:glass_bottle").unwrap_or(0) as i32;
    let bottle = ItemStack::new(bottle_id, 1);
    // player.setItemInHand(hand, ItemUtils.createFilledResult(itemStack, player, new ItemStack(GLASS_BOTTLE)))
    let result = create_filled_result(c, &stack, bottle);
    crate::interact::hand::set_held(c, ctx.hand, result);
    // level.setBlockAndUpdate(pos, MUD)
    level::set_block(c, pos, mud, 3);
    IResult::SUCCESS
}

// ───────────────────── 26.3: axes, shovels and hoes are plain Items with a block_transformer ─────────────────────

/// `BlockTransformers.SHOVEL` / `AXE` / `HOE`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Transformer {
    Shovel,
    Axe,
    Hoe,
}

/// The 21 vanilla axes, shovels and hoes of 26.3 Items.java (`Item.Properties.axe/hoe/shovel`) by item id.
// SEAM registry: the component holds a `Holder<BlockTransformer>` from a data-driven registry that
// golem's item data cannot resolve, so the vanilla tools are mapped to their transformer by item name.
fn transformer_table() -> &'static HashMap<u32, Transformer> {
    static M: OnceLock<HashMap<u32, Transformer>> = OnceLock::new();
    M.get_or_init(|| {
        let d = golem::data::get(Version::V26_3);
        let mut m = HashMap::new();
        for tier in ["wooden", "copper", "stone", "golden", "iron", "diamond", "netherite"] {
            for (suffix, t) in [("shovel", Transformer::Shovel), ("axe", Transformer::Axe), ("hoe", Transformer::Hoe)] {
                if let Some(id) = d.item_id(&format!("minecraft:{tier}_{suffix}")) {
                    m.insert(id, t);
                }
            }
        }
        m
    })
}

/// `Item.useOn(context)` in 26.3: `blockTransformer != null ? transformBlock(context) : PASS`.
pub(super) fn item_block_transformer_use_on(c: &mut Client, ctx: &UseOnCtx) -> IResult {
    if c.v < Version::V26_3 {
        return IResult::Pass;
    }
    let item = crate::interact::hand::held(c, ctx.hand).item;
    match transformer_table().get(&(item.max(0) as u32)).copied() {
        Some(t) => transform_block(c, ctx, t),
        None => IResult::Pass,
    }
}

/// The `BlockTransformer.BlockTransformData.blockStateProvider` of one rule (a `RuleBasedStateProvider`
/// or a `CopyPropertiesProvider`), with its predicates folded in.
#[derive(Clone, Copy)]
enum Group {
    /// the copper blocks that are neither a `CopperChestBlock` nor a `DoorBlock`
    Rules,
    Chest,
    Door,
}

#[derive(Clone, Copy)]
enum Rule {
    /// `BlockTags.TURNS_INTO_DIRT_PATH` and air above → `Blocks.DIRT_PATH`
    DirtPath,
    /// hoe: `TURNS_INTO_FARMLAND` and air above → `FARMLAND`; `COARSE_DIRT` and air above → `DIRT`
    HoeDefault,
    /// `ROOTED_DIRT` → `DIRT` (no air check)
    RootedDirtToDirt,
    /// axe: the `STRIPPABLES` block with its properties copied
    Strip,
    /// axe: `WeatheringCopper.PREVIOUS_BY_BLOCK` with the properties copied
    Scrape(Group),
    /// axe: `HoneycombItem.WAX_OFF_BY_BLOCK` with the properties copied
    WaxOff(Group),
}

struct TransformData {
    rule: Rule,
    /// `disallowedFaces` = [DOWN]
    disallow_down: bool,
    update_from_neighbors: bool,
}

const SHOVEL_DATA: &[TransformData] = &[TransformData { rule: Rule::DirtPath, disallow_down: true, update_from_neighbors: true }];

const HOE_DATA: &[TransformData] = &[
    TransformData { rule: Rule::HoeDefault, disallow_down: true, update_from_neighbors: true },
    TransformData { rule: Rule::RootedDirtToDirt, disallow_down: false, update_from_neighbors: true },
];

const AXE_DATA: &[TransformData] = &[
    TransformData { rule: Rule::Strip, disallow_down: false, update_from_neighbors: true },
    TransformData { rule: Rule::Scrape(Group::Rules), disallow_down: false, update_from_neighbors: true },
    TransformData { rule: Rule::Scrape(Group::Chest), disallow_down: false, update_from_neighbors: false },
    TransformData { rule: Rule::Scrape(Group::Door), disallow_down: false, update_from_neighbors: false },
    TransformData { rule: Rule::WaxOff(Group::Rules), disallow_down: false, update_from_neighbors: true },
    TransformData { rule: Rule::WaxOff(Group::Chest), disallow_down: false, update_from_neighbors: false },
    TransformData { rule: Rule::WaxOff(Group::Door), disallow_down: false, update_from_neighbors: false },
];

fn in_group(t: &Table, state: u16, g: Group) -> bool {
    let chest = t.instance_of(state, "CopperChestBlock");
    let door = t.instance_of(state, "DoorBlock");
    match g {
        Group::Rules => !chest && !door,
        Group::Chest => chest,
        Group::Door => door,
    }
}

/// `RuleBasedStateProvider.getOptionalState` for one data entry: the rule's state, or None.
fn apply_rule(lv: &Lv, rule: Rule, state: u16, pos: BlockPos) -> Option<u16> {
    let t = lv.t;
    let air_above = || lv.in_tag(lv.get(pos.above()), "air");
    match rule {
        Rule::DirtPath => (lv.in_tag(state, "turns_into_dirt_path") && air_above()).then(|| t.default_of("minecraft:dirt_path")),
        Rule::HoeDefault => {
            if lv.in_tag(state, "turns_into_farmland") && air_above() {
                Some(t.default_of("minecraft:farmland"))
            } else if t.is_block(state, "minecraft:coarse_dirt") && air_above() {
                Some(t.default_of("minecraft:dirt"))
            } else {
                None
            }
        }
        Rule::RootedDirtToDirt => t.is_block(state, "minecraft:rooted_dirt").then(|| t.default_of("minecraft:dirt")),
        Rule::Strip => {
            // 26.3's axeStrippables adds the poplar wood and log
            let extra: &[(&str, &str)] = if lv.v() >= Version::V26_3 { POPLAR_STRIPPABLES } else { &[] };
            let name = block_name(t, state);
            let Some(&(_, stripped)) = STRIPPABLES.iter().chain(extra.iter()).find(|(from, _)| *from == name) else { return None };
            Some(with_properties_of(t, t.block_id(stripped)?, state))
        }
        Rule::Scrape(g) => {
            if !in_group(t, state, g) {
                return None;
            }
            let prev = previous_copper_block_of(t, t.block_of(state))?;
            Some(with_properties_of(t, prev, state))
        }
        Rule::WaxOff(g) => {
            if !in_group(t, state, g) {
                return None;
            }
            let off = wax_off_block_of(t, t.block_of(state))?;
            Some(with_properties_of(t, off, state))
        }
    }
}

/// `Block.updateFromNeighbourShapes(state, level, pos)`: `UPDATE_SHAPE_ORDER` = W, E, N, S, D, U.
fn update_from_neighbour_shapes(lv: &Lv, state: u16, pos: BlockPos) -> u16 {
    let mut s = state;
    for dir in [Direction::West, Direction::East, Direction::North, Direction::South, Direction::Down, Direction::Up] {
        let n = pos.relative(dir);
        s = blocks::update_shape(lv, s, pos, dir, n, lv.get(n));
    }
    s
}

/// `BlockTransformer.transformBlock(context)` for the client: the first data entry whose rule
/// applies sets the block (`level.setBlock(pos, updatedShape, 11)`), else PASS.
fn transform_block(c: &mut Client, ctx: &UseOnCtx, transformer: Transformer) -> IResult {
    // playerHasBlockingItemUseIntent: the same check the 26.2 axe makes
    if axe_player_has_blocking_item_use_intent(c, ctx) {
        return IResult::Pass;
    }
    let pos = ctx.hit.pos;
    let face = ctx.hit.direction;
    let datas = match transformer {
        Transformer::Shovel => SHOVEL_DATA,
        Transformer::Axe => AXE_DATA,
        Transformer::Hoe => HOE_DATA,
    };
    let new_state = {
        let Some(lv) = Lv::new(c) else { return IResult::Pass };
        let old = lv.get(pos);
        datas.iter().find_map(|d| {
            if d.disallow_down && face == Direction::Down {
                return None;
            }
            let s = apply_rule(&lv, d.rule, old, pos)?;
            Some(if d.update_from_neighbors { update_from_neighbour_shapes(&lv, s, pos) } else { s })
        })
    };
    match new_state {
        Some(s) => {
            // SEAM damage: itemInHand.hurtAndBreak(itemDamagePerUse) also runs on the client; golem
            // keeps no client-side tool damage (the 26.2 axe, shovel and hoe paths skip it too).
            level::set_block(c, pos, s, 11);
            IResult::SUCCESS
        }
        None => IResult::Pass,
    }
}
