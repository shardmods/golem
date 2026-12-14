//! Batch "terrain" (ported from ref/src/26.2/net/minecraft/world/level/block): FallingBlock ConcretePowderBlock FarmlandBlock DirtPathBlock BaseFireBlock FireBlock SoulFireBlock LiquidBlock BubbleColumnBlock NetherPortalBlock ScaffoldingBlock TurtleEggBlock LeavesBlock HugeMushroomBlock HeavyCoreBlock WaterloggedTransparentBlock ConduitBlock CreakingHeartBlock PotentSulfurBlock SpeleothemBlock BrushableBlock InfestedRotatedPillarBlock EndPortalFrameBlock GlazedTerracottaBlock CarvedPumpkinBlock DriedGhastBlock BellBlock.

use super::{can_be_replaced_default, can_survive, item_is_block_item, BlockClass, Lv, UseHit};
use crate::client::Client;
use crate::interact::place::PlaceCtx;
use crate::interact::result::IResult;
use crate::interact::world::{dir_name, Table};
use golem::data::SupportType;
use golem_math::direction::Axis;
use golem_math::{BlockPos, Direction};
use golem_proto::item::ItemStack;
use golem_proto::Version;
use super::plants::{air_above_in_build_height, has_spreadable_neighbour_pos, inside_build_height};

pub(super) const CLASSES: &[BlockClass] = &[
    BlockClass { name: "FallingBlock", update_shape: Some(falling_block_update_shape), ..BlockClass::EMPTY },
    BlockClass {
        name: "ConcretePowderBlock",
        get_state_for_placement: Some(concrete_powder_get_state_for_placement),
        update_shape: Some(concrete_powder_update_shape),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "FarmlandBlock",
        get_state_for_placement: Some(farmland_get_state_for_placement),
        can_survive: Some(farmland_can_survive),
        update_shape: Some(farmland_update_shape),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "DirtPathBlock",
        get_state_for_placement: Some(dirt_path_get_state_for_placement),
        can_survive: Some(dirt_path_can_survive),
        update_shape: Some(dirt_path_update_shape),
        ..BlockClass::EMPTY
    },
    // 26.3: DirtPathBlock was renamed PathBlock (same methods, base block DIRT)
    BlockClass {
        name: "PathBlock",
        get_state_for_placement: Some(dirt_path_get_state_for_placement),
        can_survive: Some(dirt_path_can_survive),
        update_shape: Some(dirt_path_update_shape),
        ..BlockClass::EMPTY
    },
    BlockClass { name: "BaseFireBlock", get_state_for_placement: Some(base_fire_get_state_for_placement), ..BlockClass::EMPTY },
    BlockClass {
        name: "FireBlock",
        get_state_for_placement: Some(fire_get_state_for_placement),
        can_survive: Some(fire_can_survive),
        update_shape: Some(fire_update_shape),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "SoulFireBlock",
        can_survive: Some(soul_fire_can_survive),
        update_shape: Some(soul_fire_update_shape),
        ..BlockClass::EMPTY
    },
    BlockClass { name: "LiquidBlock", update_shape: Some(liquid_block_update_shape), ..BlockClass::EMPTY },
    BlockClass {
        name: "BubbleColumnBlock",
        can_survive: Some(bubble_column_can_survive),
        update_shape: Some(bubble_column_update_shape),
        ..BlockClass::EMPTY
    },
    BlockClass { name: "NetherPortalBlock", update_shape: Some(nether_portal_update_shape), ..BlockClass::EMPTY },
    BlockClass {
        name: "ScaffoldingBlock",
        get_state_for_placement: Some(scaffolding_get_state_for_placement),
        can_be_replaced: Some(scaffolding_can_be_replaced),
        can_survive: Some(scaffolding_can_survive),
        update_shape: Some(scaffolding_update_shape),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "TurtleEggBlock",
        get_state_for_placement: Some(turtle_egg_get_state_for_placement),
        can_be_replaced: Some(turtle_egg_can_be_replaced),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "LeavesBlock",
        get_state_for_placement: Some(leaves_get_state_for_placement),
        update_shape: Some(leaves_update_shape),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "HugeMushroomBlock",
        get_state_for_placement: Some(huge_mushroom_get_state_for_placement),
        update_shape: Some(huge_mushroom_update_shape),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "HeavyCoreBlock",
        get_state_for_placement: Some(heavy_core_get_state_for_placement),
        update_shape: Some(heavy_core_update_shape),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "WaterloggedTransparentBlock",
        get_state_for_placement: Some(waterlogged_transparent_get_state_for_placement),
        update_shape: Some(waterlogged_transparent_update_shape),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "ConduitBlock",
        get_state_for_placement: Some(conduit_get_state_for_placement),
        update_shape: Some(conduit_update_shape),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "CreakingHeartBlock",
        get_state_for_placement: Some(creaking_heart_get_state_for_placement),
        update_shape: Some(creaking_heart_update_shape),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "PotentSulfurBlock",
        get_state_for_placement: Some(potent_sulfur_get_state_for_placement),
        update_shape: Some(potent_sulfur_update_shape),
        ..BlockClass::EMPTY
    },
    // 26.1.2: PointedDripstoneBlock declares getStateForPlacement / canSurvive / updateShape itself
    // (the SpeleothemBlock parent is 26.2+). From 26.2 on these forward to the SpeleothemBlock code.
    BlockClass {
        name: "PointedDripstoneBlock",
        get_state_for_placement: Some(pointed_dripstone_get_state_for_placement),
        can_survive: Some(pointed_dripstone_can_survive),
        update_shape: Some(pointed_dripstone_update_shape),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "SpeleothemBlock",
        get_state_for_placement: Some(speleothem_get_state_for_placement),
        can_survive: Some(speleothem_can_survive),
        update_shape: Some(speleothem_update_shape),
        ..BlockClass::EMPTY
    },
    BlockClass { name: "BrushableBlock", update_shape: Some(brushable_update_shape), ..BlockClass::EMPTY },
    BlockClass {
        name: "InfestedRotatedPillarBlock",
        get_state_for_placement: Some(infested_rotated_pillar_get_state_for_placement),
        ..BlockClass::EMPTY
    },
    BlockClass { name: "EndPortalFrameBlock", get_state_for_placement: Some(end_portal_frame_get_state_for_placement), ..BlockClass::EMPTY },
    BlockClass {
        name: "GlazedTerracottaBlock",
        get_state_for_placement: Some(glazed_terracotta_get_state_for_placement),
        ..BlockClass::EMPTY
    },
    BlockClass { name: "CarvedPumpkinBlock", get_state_for_placement: Some(carved_pumpkin_get_state_for_placement), ..BlockClass::EMPTY },
    BlockClass {
        name: "DriedGhastBlock",
        get_state_for_placement: Some(dried_ghast_get_state_for_placement),
        update_shape: Some(dried_ghast_update_shape),
        set_placed_by: Some(dried_ghast_set_placed_by),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "BellBlock",
        get_state_for_placement: Some(bell_get_state_for_placement),
        can_survive: Some(bell_can_survive),
        update_shape: Some(bell_update_shape),
        use_without_item: Some(bell_use_without_item),
        ..BlockClass::EMPTY
    },
    // BonemealableBlock.isValidBonemealTarget (grass family, nylium, netherrack, rooted dirt, mangrove leaves)
    BlockClass { name: "GrassBlock", is_valid_bonemeal_target: Some(grass_is_valid_bonemeal_target), ..BlockClass::EMPTY },
    BlockClass { name: "NyliumBlock", is_valid_bonemeal_target: Some(nylium_is_valid_bonemeal_target), ..BlockClass::EMPTY },
    BlockClass { name: "NetherrackBlock", is_valid_bonemeal_target: Some(netherrack_is_valid_bonemeal_target), ..BlockClass::EMPTY },
    BlockClass { name: "RootedDirtBlock", is_valid_bonemeal_target: Some(rooted_dirt_is_valid_bonemeal_target), ..BlockClass::EMPTY },
    BlockClass { name: "ShortDryGrassBlock", is_valid_bonemeal_target: Some(short_dry_grass_is_valid_bonemeal_target), ..BlockClass::EMPTY },
    BlockClass { name: "TallDryGrassBlock", is_valid_bonemeal_target: Some(tall_dry_grass_is_valid_bonemeal_target), ..BlockClass::EMPTY },
    BlockClass { name: "TallGrassBlock", is_valid_bonemeal_target: Some(tall_grass_is_valid_bonemeal_target), ..BlockClass::EMPTY },
    BlockClass { name: "MangroveLeavesBlock", is_valid_bonemeal_target: Some(mangrove_leaves_is_valid_bonemeal_target), ..BlockClass::EMPTY },
];

// ---------------------------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------------------------

/// `pos.relative(direction, distance)` (`BlockPos.relative(Direction, int)`)
fn relative_n(pos: BlockPos, d: Direction, n: i32) -> BlockPos {
    pos.offset(d.step_x() * n, d.step_y() * n, d.step_z() * n)
}

/// `ConcretePowderBlock.canSolidify(state)`: `state.getFluidState().is(FluidTags.WATER)`
fn can_solidify(lv: &Lv, state: u16) -> bool {
    lv.t.fluid_in_water_tag(state)
}

/// `ConcretePowderBlock.touchesLiquid(level, pos)`
fn touches_liquid(lv: &Lv, pos: BlockPos) -> bool {
    let t = lv.t;
    let mut touches = false;
    // `testPos` is a mutable copy of `pos` that the loop moves; the first DOWN test reads `pos` itself.
    let mut test_pos = pos;
    for direction in Direction::VALUES {
        let mut block_state = lv.get(test_pos);
        if direction != Direction::Down || can_solidify(lv, block_state) {
            test_pos = pos.relative(direction);
            block_state = lv.get(test_pos);
            if can_solidify(lv, block_state) && !t.face_sturdy(block_state, direction.opposite(), SupportType::Full) {
                touches = true;
                break;
            }
        }
    }
    touches
}

/// `ConcretePowderBlock.shouldSolidify(level, pos, replacedBlock)`
fn should_solidify(lv: &Lv, pos: BlockPos, replaced_block: u16) -> bool {
    can_solidify(lv, replaced_block) || touches_liquid(lv, pos)
}

/// `ConcretePowderBlock.concrete.defaultBlockState()`: the `_concrete` block of a `_concrete_powder` block.
fn concrete_default(lv: &Lv, block: u32) -> u16 {
    let t = lv.t;
    let name = t.d.state_block(t.default_state(block) as u32).name.replacen("_concrete_powder", "_concrete", 1);
    t.default_of(&name)
}

/// `FallingBlock.updateShape(...)`: schedules a server tick, then `super.updateShape` (no change).
fn falling_block_update_shape(_lv: &Lv, state: u16, _pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    state
}

/// `ConcretePowderBlock.getStateForPlacement(context)`
fn concrete_powder_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let pos = ctx.clicked_pos();
    let replaced_block = lv.get(pos);
    if should_solidify(lv, pos, replaced_block) {
        Some(concrete_default(lv, block))
    } else {
        Some(lv.t.default_state(block))
    }
}

/// `ConcretePowderBlock.updateShape(...)`
fn concrete_powder_update_shape(lv: &Lv, state: u16, pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    if touches_liquid(lv, pos) {
        concrete_default(lv, lv.t.block_of(state))
    } else {
        // super.updateShape (FallingBlock): unchanged
        state
    }
}

// ---------------------------------------------------------------------------------------------
// FarmlandBlock
// ---------------------------------------------------------------------------------------------

/// `FarmlandBlock.getStateForPlacement(context)`
fn farmland_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let default = lv.t.default_state(block);
    if !can_survive(lv, default, ctx.clicked_pos()) {
        Some(lv.t.default_of("minecraft:dirt"))
    } else {
        Some(default)
    }
}

/// `FarmlandBlock.shouldMaintainFarmland(level, pos)`
fn should_maintain_farmland(lv: &Lv, pos: BlockPos) -> bool {
    lv.in_tag(lv.get(pos.above()), "maintains_farmland")
}

/// `FarmlandBlock.canSurvive(state, level, pos)`
fn farmland_can_survive(lv: &Lv, _state: u16, pos: BlockPos) -> bool {
    let above_state = lv.get(pos.above());
    !lv.t.flags(above_state).is_solid() || should_maintain_farmland(lv, pos)
}

/// `FarmlandBlock.updateShape(...)`: schedules a tick when it cannot survive, then `super` (no change).
fn farmland_update_shape(_lv: &Lv, state: u16, _pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    state
}

// ---------------------------------------------------------------------------------------------
// DirtPathBlock
// ---------------------------------------------------------------------------------------------

/// `DirtPathBlock.getStateForPlacement(context)`
fn dirt_path_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let default = lv.t.default_state(block);
    if !can_survive(lv, default, ctx.clicked_pos()) {
        // SEAM entity push: Block.pushEntitiesUp(...) teleports entities that stand in the slab the
        // dirt adds; only its returned state (the DIRT default) is ported here.
        Some(lv.t.default_of("minecraft:dirt"))
    } else {
        Some(default)
    }
}

/// `DirtPathBlock.canSurvive(state, level, pos)`
fn dirt_path_can_survive(lv: &Lv, _state: u16, pos: BlockPos) -> bool {
    let above_state = lv.get(pos.above());
    !lv.t.flags(above_state).is_solid() || lv.t.instance_of(above_state, "FenceGateBlock")
}

/// `DirtPathBlock.updateShape(...)`: schedules a tick when it cannot survive, then `super` (no change).
fn dirt_path_update_shape(_lv: &Lv, state: u16, _pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    state
}

// ---------------------------------------------------------------------------------------------
// BaseFireBlock / FireBlock / SoulFireBlock
// ---------------------------------------------------------------------------------------------

/// `SoulFireBlock.canSurviveOnBlock(state)`: `state.is(BlockTags.SOUL_FIRE_BASE_BLOCKS)`
fn can_survive_on_soul_fire_block(lv: &Lv, state: u16) -> bool {
    lv.in_tag(state, "soul_fire_base_blocks")
}

/// `BaseFireBlock.getState(level, pos)` (static)
pub(crate) fn base_fire_get_state(lv: &Lv, pos: BlockPos) -> u16 {
    let below_state = lv.get(pos.below());
    if can_survive_on_soul_fire_block(lv, below_state) {
        lv.t.default_of("minecraft:soul_fire")
    } else {
        fire_state_for_placement(lv, pos)
    }
}

/// `BaseFireBlock.getStateForPlacement(context)`
fn base_fire_get_state_for_placement(lv: &Lv, _block: u32, ctx: &PlaceCtx) -> Option<u16> {
    Some(base_fire_get_state(lv, ctx.clicked_pos()))
}

/// `FireBlock.PROPERTY_BY_DIRECTION.get(direction)` (no DOWN property).
fn fire_property_by_direction(d: Direction) -> Option<&'static str> {
    match d {
        Direction::North => Some("north"),
        Direction::East => Some("east"),
        Direction::South => Some("south"),
        Direction::West => Some("west"),
        Direction::Up => Some("up"),
        Direction::Down => None,
    }
}

/// `FireBlock.igniteOdds.getInt(block)`: 0 when the block was never set flammable
/// (`FireBlock.bootStrap`'s table, dumped per version into data/state_facts_<ver>.txt).
fn ignite_odds_of_block(lv: &Lv, state: u16) -> i32 {
    lv.t.ignite_odds(state)
}

/// `FireBlock.getIgniteOdds(state)`
fn get_ignite_odds(lv: &Lv, state: u16) -> i32 {
    let t = lv.t;
    if t.has_prop(state, "waterlogged") && t.get_bool(state, "waterlogged") {
        0
    } else {
        ignite_odds_of_block(lv, state)
    }
}

/// `FireBlock.canBurn(state)`
fn can_burn(lv: &Lv, state: u16) -> bool {
    get_ignite_odds(lv, state) > 0
}

/// `FireBlock.getStateWithAge(level, pos, age)` (private)
fn fire_get_state_with_age(lv: &Lv, pos: BlockPos, age: i32) -> u16 {
    let state_for_placement = base_fire_get_state(lv, pos);
    if lv.t.is_block(state_for_placement, "minecraft:fire") {
        lv.t.with_int(state_for_placement, "age", age)
    } else {
        state_for_placement
    }
}

/// `FireBlock.isValidFireLocation(level, pos)` (private)
fn is_valid_fire_location(lv: &Lv, pos: BlockPos) -> bool {
    Direction::VALUES.iter().any(|&d| can_burn(lv, lv.get(pos.relative(d))))
}

/// `FireBlock.canSurvive(state, level, pos)`
fn fire_can_survive(lv: &Lv, _state: u16, pos: BlockPos) -> bool {
    let below = pos.below();
    lv.face_sturdy(below, Direction::Up, SupportType::Full) || is_valid_fire_location(lv, pos)
}

/// `FireBlock.updateShape(...)`
fn fire_update_shape(lv: &Lv, state: u16, pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    if fire_can_survive(lv, state, pos) {
        fire_get_state_with_age(lv, pos, lv.t.get_int(state, "age"))
    } else {
        lv.t.air
    }
}

/// `FireBlock.getStateForPlacement(level, pos)` (protected overload used by `getStateForPlacement(context)`).
fn fire_state_for_placement(lv: &Lv, pos: BlockPos) -> u16 {
    let t = lv.t;
    let below = pos.below();
    let below_state = lv.get(below);
    if !can_burn(lv, below_state) && !lv.face_sturdy(below, Direction::Up, SupportType::Full) {
        let mut result = t.default_of("minecraft:fire");
        for d in Direction::VALUES {
            if let Some(property) = fire_property_by_direction(d) {
                result = t.with_bool(result, property, can_burn(lv, lv.get(pos.relative(d))));
            }
        }
        result
    } else {
        t.default_of("minecraft:fire")
    }
}

/// `FireBlock.getStateForPlacement(context)`
fn fire_get_state_for_placement(lv: &Lv, _block: u32, ctx: &PlaceCtx) -> Option<u16> {
    Some(fire_state_for_placement(lv, ctx.clicked_pos()))
}

/// `SoulFireBlock.canSurvive(state, level, pos)`
fn soul_fire_can_survive(lv: &Lv, _state: u16, pos: BlockPos) -> bool {
    can_survive_on_soul_fire_block(lv, lv.get(pos.below()))
}

/// `SoulFireBlock.updateShape(...)`
fn soul_fire_update_shape(lv: &Lv, state: u16, pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    if soul_fire_can_survive(lv, state, pos) {
        lv.t.default_of("minecraft:soul_fire")
    } else {
        lv.t.air
    }
}

// ---------------------------------------------------------------------------------------------
// LiquidBlock / BubbleColumnBlock
// ---------------------------------------------------------------------------------------------

/// `LiquidBlock.updateShape(...)`: only schedules ticks (server), then `super` (no change).
fn liquid_block_update_shape(_lv: &Lv, state: u16, _pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    state
}

/// `BubbleColumnBlock.canSurvive(state, level, pos)`
fn bubble_column_can_survive(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let below_state = lv.get(pos.below());
    lv.t.same_block(below_state, state)
        || lv.in_tag(below_state, "enables_bubble_column_push_up")
        || lv.in_tag(below_state, "enables_bubble_column_drag_down")
}

/// `BubbleColumnBlock.updateShape(...)`: only schedules ticks (server), then `super` (no change).
fn bubble_column_update_shape(_lv: &Lv, state: u16, _pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    state
}

// ---------------------------------------------------------------------------------------------
// NetherPortalBlock
// ---------------------------------------------------------------------------------------------

/// `PortalShape.isEmpty(state)`: `state.isAir() || state.is(BlockTags.FIRE) || state.is(Blocks.NETHER_PORTAL)`
fn portal_is_empty(lv: &Lv, state: u16) -> bool {
    let t = lv.t;
    t.flags(state).is_air() || lv.in_tag(state, "fire") || t.is_block(state, "minecraft:nether_portal")
}

/// `PortalShape.FRAME.test(state, ...)`: `state.is(Blocks.OBSIDIAN)`
fn portal_is_frame(lv: &Lv, state: u16) -> bool {
    lv.t.is_block(state, "minecraft:obsidian")
}

/// `PortalShape.getDistanceUntilEdgeAboveFrame(level, pos, direction)`
fn portal_distance_until_edge_above_frame(lv: &Lv, pos: BlockPos, direction: Direction) -> i32 {
    for width in 0..=21 {
        let block_pos = relative_n(pos, direction, width);
        let block_state = lv.get(block_pos);
        if !portal_is_empty(lv, block_state) {
            if portal_is_frame(lv, block_state) {
                return width;
            }
            break;
        }
        let below_state = lv.get(block_pos.below());
        if !portal_is_frame(lv, below_state) {
            break;
        }
    }
    0
}

/// `PortalShape.calculateBottomLeft(level, rightDir, pos)`; None when there is no bottom-left corner.
fn portal_calculate_bottom_left(lv: &Lv, right_dir: Direction, mut pos: BlockPos) -> Option<BlockPos> {
    let min_y = lv.min_y().max(pos.y - 21);
    while pos.y > min_y && portal_is_empty(lv, lv.get(pos.below())) {
        pos = pos.below();
    }
    let left_dir = right_dir.opposite();
    let edge = portal_distance_until_edge_above_frame(lv, pos, left_dir) - 1;
    if edge < 0 {
        None
    } else {
        Some(relative_n(pos, left_dir, edge))
    }
}

/// `PortalShape.calculateWidth(level, bottomLeft, rightDir)`
fn portal_calculate_width(lv: &Lv, bottom_left: BlockPos, right_dir: Direction) -> i32 {
    let width = portal_distance_until_edge_above_frame(lv, bottom_left, right_dir);
    if (2..=21).contains(&width) {
        width
    } else {
        0
    }
}

/// `PortalShape.hasTopFrame(...)`
fn portal_has_top_frame(lv: &Lv, bottom_left: BlockPos, right_dir: Direction, width: i32, height: i32) -> bool {
    for i in 0..width {
        let frame_pos = relative_n(bottom_left.above_n(height), right_dir, i);
        if !portal_is_frame(lv, lv.get(frame_pos)) {
            return false;
        }
    }
    true
}

/// `PortalShape.getDistanceUntilTop(...)`: (height, portal block count)
fn portal_distance_until_top(lv: &Lv, bottom_left: BlockPos, right_dir: Direction, width: i32) -> (i32, i32) {
    let mut portal_block_count = 0;
    for height in 0..21 {
        let base = bottom_left.above_n(height);
        let left_frame = relative_n(base, right_dir, -1);
        if !portal_is_frame(lv, lv.get(left_frame)) {
            return (height, portal_block_count);
        }
        let right_frame = relative_n(base, right_dir, width);
        if !portal_is_frame(lv, lv.get(right_frame)) {
            return (height, portal_block_count);
        }
        for i in 0..width {
            let p = relative_n(base, right_dir, i);
            let state = lv.get(p);
            if !portal_is_empty(lv, state) {
                return (height, portal_block_count);
            }
            if lv.t.is_block(state, "minecraft:nether_portal") {
                portal_block_count += 1;
            }
        }
    }
    (21, portal_block_count)
}

/// `PortalShape.findAnyShape(level, pos, axis).isComplete()`: a complete (valid, fully filled) portal
/// frame interior exists around `pos` on `axis`.
fn portal_shape_is_complete(lv: &Lv, pos: BlockPos, axis: Axis) -> bool {
    let right_dir = if axis == Axis::X { Direction::West } else { Direction::South };
    // No bottom-left corner: PortalShape(axis, 0, rightDir, pos, 0, 0), not valid.
    let Some(bottom_left) = portal_calculate_bottom_left(lv, right_dir, pos) else {
        return false;
    };
    let width = portal_calculate_width(lv, bottom_left, right_dir);
    if width == 0 {
        return false;
    }
    let (raw_height, portal_block_count) = portal_distance_until_top(lv, bottom_left, right_dir, width);
    // calculateHeight: an invalid height or missing top frame gives height 0, which is not valid.
    let height = if (3..=21).contains(&raw_height) && portal_has_top_frame(lv, bottom_left, right_dir, width, raw_height) { raw_height } else { 0 };
    // isValid: width in 2..=21 (ensured above) and height in 3..=21; isComplete: every interior block is a portal.
    height >= 3 && portal_block_count == width * height
}

/// `NetherPortalBlock.updateShape(...)`
fn nether_portal_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, _neighbour_pos: BlockPos, neighbour_state: u16) -> u16 {
    let t = lv.t;
    let update_axis = direction.axis();
    let axis = match t.prop(state, "axis") {
        Some("z") => Axis::Z,
        _ => Axis::X,
    };
    let wrong_axis = axis != update_axis && update_axis.is_horizontal();
    if !wrong_axis && !t.same_block(neighbour_state, state) && !portal_shape_is_complete(lv, pos, axis) {
        t.air
    } else {
        state
    }
}

// ---------------------------------------------------------------------------------------------
// ScaffoldingBlock
// ---------------------------------------------------------------------------------------------

/// `ScaffoldingBlock.getDistance(level, pos)` (static)
fn scaffolding_get_distance(lv: &Lv, pos: BlockPos) -> i32 {
    let t = lv.t;
    let below_pos = pos.below();
    let below_state = lv.get(below_pos);
    let mut distance = 7;
    if t.is_block(below_state, "minecraft:scaffolding") {
        distance = t.get_int(below_state, "distance");
    } else if lv.face_sturdy(below_pos, Direction::Up, SupportType::Full) {
        return 0;
    }
    for direction in [Direction::North, Direction::East, Direction::South, Direction::West] {
        let relative_state = lv.get(pos.relative(direction));
        if t.is_block(relative_state, "minecraft:scaffolding") {
            distance = distance.min(t.get_int(relative_state, "distance") + 1);
            if distance == 1 {
                break;
            }
        }
    }
    distance
}

/// `ScaffoldingBlock.isBottom(level, pos, distance)` (private)
fn scaffolding_is_bottom(lv: &Lv, block: u32, pos: BlockPos, distance: i32) -> bool {
    distance > 0 && lv.t.block_of(lv.get(pos.below())) != block
}

/// `ScaffoldingBlock.getStateForPlacement(context)`
fn scaffolding_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let pos = ctx.clicked_pos();
    let distance = scaffolding_get_distance(lv, pos);
    let state = t.default_state(block);
    let state = t.with_bool(state, "waterlogged", lv.fluid_is_water(pos));
    let state = t.with_int(state, "distance", distance);
    Some(t.with_bool(state, "bottom", scaffolding_is_bottom(lv, block, pos, distance)))
}

/// `ScaffoldingBlock.canBeReplaced(state, context)`
fn scaffolding_can_be_replaced(lv: &Lv, state: u16, ctx: &PlaceCtx) -> bool {
    item_is_block_item(lv.t, &ctx.item, lv.t.block_of(state))
}

/// `ScaffoldingBlock.canSurvive(state, level, pos)`
fn scaffolding_can_survive(lv: &Lv, _state: u16, pos: BlockPos) -> bool {
    scaffolding_get_distance(lv, pos) < 7
}

/// `ScaffoldingBlock.updateShape(...)`: ticks only (the client branch is skipped), then the state.
fn scaffolding_update_shape(_lv: &Lv, state: u16, _pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    state
}

// ---------------------------------------------------------------------------------------------
// TurtleEggBlock
// ---------------------------------------------------------------------------------------------

/// `TurtleEggBlock.canBeReplaced(state, context)`
fn turtle_egg_can_be_replaced(lv: &Lv, state: u16, ctx: &PlaceCtx) -> bool {
    let t = lv.t;
    if !ctx.is_secondary_use_active() && item_is_block_item(t, &ctx.item, t.block_of(state)) && t.get_int(state, "eggs") < 4 {
        true
    } else {
        can_be_replaced_default(lv, state, ctx)
    }
}

/// `TurtleEggBlock.getStateForPlacement(context)`
fn turtle_egg_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let state = lv.get(ctx.clicked_pos());
    if t.block_of(state) == block {
        Some(t.with_int(state, "eggs", (t.get_int(state, "eggs") + 1).min(4)))
    } else {
        Some(t.default_state(block))
    }
}

// ---------------------------------------------------------------------------------------------
// LeavesBlock
// ---------------------------------------------------------------------------------------------

/// `LeavesBlock.getOptionalDistanceAt(state)` as `getDistanceAt` (`orElse(7)`).
fn leaves_get_distance_at(lv: &Lv, state: u16) -> i32 {
    let t = lv.t;
    if lv.in_tag(state, "prevents_nearby_leaf_decay") {
        0
    } else if t.has_prop(state, "distance") {
        t.get_int(state, "distance")
    } else {
        7
    }
}

/// `LeavesBlock.updateDistance(state, level, pos)` (static)
fn leaves_update_distance(lv: &Lv, state: u16, pos: BlockPos) -> u16 {
    let mut new_distance = 7;
    for direction in Direction::VALUES {
        new_distance = new_distance.min(leaves_get_distance_at(lv, lv.get(pos.relative(direction))) + 1);
        if new_distance == 1 {
            break;
        }
    }
    lv.t.with_int(state, "distance", new_distance)
}

/// `LeavesBlock.getStateForPlacement(context)`
fn leaves_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let clicked = ctx.clicked_pos();
    let state = t.default_state(block);
    let state = t.with_bool(state, "persistent", true);
    let state = t.with_bool(state, "waterlogged", lv.fluid_is_water(clicked));
    Some(leaves_update_distance(lv, state, clicked))
}

/// `LeavesBlock.updateShape(...)`: schedules ticks only, then returns the state.
fn leaves_update_shape(_lv: &Lv, state: u16, _pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    state
}

// ---------------------------------------------------------------------------------------------
// HugeMushroomBlock
// ---------------------------------------------------------------------------------------------

/// `HugeMushroomBlock.getStateForPlacement(context)`
fn huge_mushroom_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let pos = ctx.clicked_pos();
    let not_this = |p: BlockPos| t.block_of(lv.get(p)) != block;
    let state = t.default_state(block);
    let state = t.with_bool(state, "down", not_this(pos.below()));
    let state = t.with_bool(state, "up", not_this(pos.above()));
    let state = t.with_bool(state, "north", not_this(pos.relative(Direction::North)));
    let state = t.with_bool(state, "east", not_this(pos.relative(Direction::East)));
    let state = t.with_bool(state, "south", not_this(pos.relative(Direction::South)));
    Some(t.with_bool(state, "west", not_this(pos.relative(Direction::West))))
}

/// `HugeMushroomBlock.updateShape(...)`
fn huge_mushroom_update_shape(lv: &Lv, state: u16, _pos: BlockPos, direction: Direction, _neighbour_pos: BlockPos, neighbour_state: u16) -> u16 {
    if lv.t.same_block(neighbour_state, state) {
        lv.t.with_bool(state, dir_name(direction), false)
    } else {
        state
    }
}

// ---------------------------------------------------------------------------------------------
// HeavyCoreBlock / WaterloggedTransparentBlock / ConduitBlock
// ---------------------------------------------------------------------------------------------

/// `HeavyCoreBlock.getStateForPlacement(context)`
fn heavy_core_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    Some(t.with_bool(t.default_state(block), "waterlogged", lv.fluid_is_water(ctx.clicked_pos())))
}

/// `HeavyCoreBlock.updateShape(...)`: ticks only, then `super` (no change).
fn heavy_core_update_shape(_lv: &Lv, state: u16, _pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    state
}

/// `WaterloggedTransparentBlock.getStateForPlacement(context)`: `super` (the default state) + WATERLOGGED.
fn waterlogged_transparent_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    Some(t.with_bool(t.default_state(block), "waterlogged", lv.fluid_is_water(ctx.clicked_pos())))
}

/// `WaterloggedTransparentBlock.updateShape(...)`: ticks only, then `super` (no change).
fn waterlogged_transparent_update_shape(_lv: &Lv, state: u16, _pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    state
}

/// `ConduitBlock.getStateForPlacement(context)`
fn conduit_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let fluid_state = lv.get(ctx.clicked_pos());
    let waterlogged = t.fluid_in_water_tag(fluid_state) && t.fluid(fluid_state).amount == 8;
    Some(t.with_bool(t.default_state(block), "waterlogged", waterlogged))
}

/// `ConduitBlock.updateShape(...)`: ticks only, then `super` (no change).
fn conduit_update_shape(_lv: &Lv, state: u16, _pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    state
}

// ---------------------------------------------------------------------------------------------
// CreakingHeartBlock
// ---------------------------------------------------------------------------------------------

/// `EnvironmentAttributes.CREAKING_ACTIVE` at `pos`.
// SEAM environment attribute: golem has no environment attributes (the overworld timeline's
// time-of-day track), so the attribute is taken as false here.
fn creaking_active(_lv: &Lv, _pos: BlockPos) -> bool {
    false
}

/// `CreakingHeartBlock.hasRequiredLogs(state, level, pos)`
fn creaking_has_required_logs(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let t = lv.t;
    let axis = t.prop(state, "axis");
    let directions = match axis {
        Some("x") => [Direction::East, Direction::West],
        Some("y") => [Direction::Up, Direction::Down],
        _ => [Direction::South, Direction::North],
    };
    for dir in directions {
        let neighbour = lv.get(pos.relative(dir));
        if !lv.in_tag(neighbour, "pale_oak_logs") || t.prop(neighbour, "axis") != axis {
            return false;
        }
    }
    true
}

/// `CreakingHeartBlock.updateState(state, level, pos)` (static)
fn creaking_update_state(lv: &Lv, state: u16, pos: BlockPos) -> u16 {
    let t = lv.t;
    let has_logs = creaking_has_required_logs(lv, state, pos);
    let disabled = t.prop_is(state, "creaking_heart_state", "uprooted");
    if has_logs && disabled {
        t.with(state, "creaking_heart_state", if creaking_active(lv, pos) { "awake" } else { "dormant" })
    } else {
        state
    }
}

/// `CreakingHeartBlock.getStateForPlacement(context)`
fn creaking_heart_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let state = t.with(t.default_state(block), "axis", axis_name(ctx.clicked_face().axis()));
    Some(creaking_update_state(lv, state, ctx.clicked_pos()))
}

/// `CreakingHeartBlock.updateShape(...)`: schedules a tick, then `super` (no change).
fn creaking_heart_update_shape(_lv: &Lv, state: u16, _pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    state
}

// ---------------------------------------------------------------------------------------------
// PotentSulfurBlock
// ---------------------------------------------------------------------------------------------

/// `PotentSulfurBlock.isSourceIfFluid(belowState)` (private static)
fn potent_sulfur_is_source_if_fluid(lv: &Lv, state: u16) -> bool {
    let t = lv.t;
    let fluid = t.fluid(state);
    t.fluid_name(state) == "minecraft:empty" || fluid.is_source()
}

/// `PotentSulfurBlock.validBlockState(state, level, pos)` (static)
fn potent_sulfur_valid_block_state(lv: &Lv, state: u16, pos: BlockPos) -> u16 {
    let t = lv.t;
    let above = lv.get(pos.above());
    // `level.getFluidState(pos.above()).isSourceOfType(Fluids.WATER)`
    if !(t.fluid_is_water(above) && t.fluid(above).is_source()) {
        return t.with(state, "potent_sulfur_state", "dry");
    }
    let below_state = lv.get(pos.below());
    if lv.in_tag(below_state, "causes_continuous_geyser_eruptions") && potent_sulfur_is_source_if_fluid(lv, below_state) {
        t.with(state, "potent_sulfur_state", "continuous")
    } else if lv.in_tag(below_state, "causes_periodic_geyser_eruptions") && potent_sulfur_is_source_if_fluid(lv, below_state) {
        // SEAM block entity: PotentSulfurBlockEntity.resetCountdown() changes no block state.
        if t.prop_is(state, "potent_sulfur_state", "erupting") {
            state
        } else {
            t.with(state, "potent_sulfur_state", "dormant")
        }
    } else {
        t.with(state, "potent_sulfur_state", "wet")
    }
}

/// `PotentSulfurBlock.getStateForPlacement(context)`
fn potent_sulfur_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    Some(potent_sulfur_valid_block_state(lv, lv.t.default_state(block), ctx.clicked_pos()))
}

/// `PotentSulfurBlock.updateShape(...)`
fn potent_sulfur_update_shape(lv: &Lv, state: u16, pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    potent_sulfur_valid_block_state(lv, state, pos)
}

// ---------------------------------------------------------------------------------------------
// SpeleothemBlock (abstract: dripstone and sulfur spikes inherit these)
// ---------------------------------------------------------------------------------------------

/// `SpeleothemBlock.isSpeleothemWithDirection(state, tipDirection)` (private static)
/// `pointed_only`: 26.1.2 `PointedDripstoneBlock.isPointedDripstoneWithDirection` (`is(POINTED_DRIPSTONE)`)
/// instead of the SPELEOTHEMS tag.
fn speleothem_is_with_direction(lv: &Lv, state: u16, tip_direction: Direction, pointed_only: bool) -> bool {
    let kind = if pointed_only { lv.t.is_block(state, "minecraft:pointed_dripstone") } else { lv.in_tag(state, "speleothems") };
    kind && lv.t.get_dir(state, "vertical_direction") == tip_direction
}

/// `SpeleothemBlock.isValidSpeleothemPlacement(level, pos, tipDirection)`; `block` is `this`.
fn speleothem_is_valid_placement(lv: &Lv, block: u32, pos: BlockPos, tip_direction: Direction, pointed_only: bool) -> bool {
    let behind_pos = pos.relative(tip_direction.opposite());
    let behind_state = lv.get(behind_pos);
    lv.face_sturdy(behind_pos, tip_direction, SupportType::Full)
        || speleothem_is_with_direction(lv, behind_state, tip_direction, pointed_only) && lv.t.block_of(behind_state) == block
}

/// `SpeleothemBlock.calculateTipDirection(level, pos, defaultTipDirection)`
fn speleothem_calculate_tip_direction(lv: &Lv, block: u32, pos: BlockPos, default_tip_direction: Direction, pointed_only: bool) -> Option<Direction> {
    if speleothem_is_valid_placement(lv, block, pos, default_tip_direction, pointed_only) {
        Some(default_tip_direction)
    } else if speleothem_is_valid_placement(lv, block, pos, default_tip_direction.opposite(), pointed_only) {
        Some(default_tip_direction.opposite())
    } else {
        None
    }
}

/// `SpeleothemBlock.calculateSpeleothemThickness(level, pos, tipDirection, mergeOpposingTips)`
fn speleothem_calculate_thickness(lv: &Lv, block: u32, pos: BlockPos, tip_direction: Direction, merge_opposing_tips: bool, pointed_only: bool) -> &'static str {
    let t = lv.t;
    let base_direction = tip_direction.opposite();
    let in_front_state = lv.get(pos.relative(tip_direction));
    if speleothem_is_with_direction(lv, in_front_state, base_direction, pointed_only) && t.block_of(in_front_state) == block {
        if !merge_opposing_tips && !t.prop_is(in_front_state, "thickness", "tip_merge") {
            "tip"
        } else {
            "tip_merge"
        }
    } else if !speleothem_is_with_direction(lv, in_front_state, tip_direction, pointed_only) {
        "tip"
    } else {
        let in_front_thickness = t.prop(in_front_state, "thickness");
        if in_front_thickness != Some("tip") && in_front_thickness != Some("tip_merge") {
            let behind_state = lv.get(pos.relative(base_direction));
            if !speleothem_is_with_direction(lv, behind_state, tip_direction, pointed_only) {
                "base"
            } else {
                "middle"
            }
        } else {
            "frustum"
        }
    }
}

/// `SpeleothemBlock.getStateForPlacement(context)`
fn speleothem_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    speleothem_get_state_for_placement_impl(lv, block, ctx, false)
}

fn speleothem_get_state_for_placement_impl(lv: &Lv, block: u32, ctx: &PlaceCtx, pointed_only: bool) -> Option<u16> {
    let t = lv.t;
    let pos = ctx.clicked_pos();
    let default_tip_direction = ctx.nearest_looking_vertical_direction().opposite();
    let tip_direction = speleothem_calculate_tip_direction(lv, block, pos, default_tip_direction, pointed_only)?;
    let merge_opposing_tips = !ctx.is_secondary_use_active();
    let thickness = speleothem_calculate_thickness(lv, block, pos, tip_direction, merge_opposing_tips, pointed_only);
    let state = t.with_dir(t.default_state(block), "vertical_direction", tip_direction);
    let state = t.with(state, "thickness", thickness);
    Some(t.with_bool(state, "waterlogged", lv.fluid_is_water(pos)))
}

/// `SpeleothemBlock.canSurvive(state, level, pos)`
fn speleothem_can_survive(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    speleothem_can_survive_impl(lv, state, pos, false)
}

fn speleothem_can_survive_impl(lv: &Lv, state: u16, pos: BlockPos, pointed_only: bool) -> bool {
    let tip = lv.t.get_dir(state, "vertical_direction");
    speleothem_is_valid_placement(lv, lv.t.block_of(state), pos, tip, pointed_only)
}

/// `SpeleothemBlock.updateShape(...)`
/// The `ticks.getBlockTicks().hasScheduledTick(pos, this)` test is always false on the client
/// (`ClientLevel.getBlockTicks()` is an empty list), so only the tick scheduling (server) is skipped.
fn speleothem_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, neighbour_pos: BlockPos, neighbour_state: u16) -> u16 {
    speleothem_update_shape_impl(lv, state, pos, direction, neighbour_pos, neighbour_state, false)
}

fn speleothem_update_shape_impl(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16, pointed_only: bool) -> u16 {
    let t = lv.t;
    if direction != Direction::Up && direction != Direction::Down {
        return state;
    }
    let tip_direction = t.get_dir(state, "vertical_direction");
    if direction == tip_direction.opposite() && !speleothem_can_survive_impl(lv, state, pos, pointed_only) {
        // ticks.scheduleTick(pos, this, 1 or 2): server only
        state
    } else {
        let merge_opposing_tips = t.prop_is(state, "thickness", "tip_merge");
        let new_thickness = speleothem_calculate_thickness(lv, t.block_of(state), pos, tip_direction, merge_opposing_tips, pointed_only);
        t.with(state, "thickness", new_thickness)
    }
}

/// `PointedDripstoneBlock.getStateForPlacement(context)`: 26.1.2 has its own copy (pointed-only tests);
/// 26.2 and later use the SpeleothemBlock code.
fn pointed_dripstone_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    speleothem_get_state_for_placement_impl(lv, block, ctx, lv.v() < Version::V26_2)
}

/// `PointedDripstoneBlock.canSurvive(state, level, pos)`
fn pointed_dripstone_can_survive(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    speleothem_can_survive_impl(lv, state, pos, lv.v() < Version::V26_2)
}

/// `PointedDripstoneBlock.updateShape(...)`
fn pointed_dripstone_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, neighbour_pos: BlockPos, neighbour_state: u16) -> u16 {
    speleothem_update_shape_impl(lv, state, pos, direction, neighbour_pos, neighbour_state, lv.v() < Version::V26_2)
}

// ---------------------------------------------------------------------------------------------
// BrushableBlock
// ---------------------------------------------------------------------------------------------

/// `BrushableBlock.updateShape(...)`: schedules a server tick, then `super` (no change).
fn brushable_update_shape(_lv: &Lv, state: u16, _pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    state
}

// ---------------------------------------------------------------------------------------------
// Axis-oriented and horizontal-facing placement
// ---------------------------------------------------------------------------------------------

/// `Direction.Axis.getSerializedName()`
fn axis_name(axis: Axis) -> &'static str {
    match axis {
        Axis::X => "x",
        Axis::Y => "y",
        Axis::Z => "z",
    }
}

/// `InfestedRotatedPillarBlock.getStateForPlacement(context)` (`RotatedPillarBlock.AXIS`)
fn infested_rotated_pillar_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    Some(t.with(t.default_state(block), "axis", axis_name(ctx.clicked_face().axis())))
}

/// `EndPortalFrameBlock.getStateForPlacement(context)`
fn end_portal_frame_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let state = t.with_dir(t.default_state(block), "facing", ctx.horizontal_direction().opposite());
    Some(t.with_bool(state, "eye", false))
}

/// `GlazedTerracottaBlock.getStateForPlacement(context)`
fn glazed_terracotta_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    Some(t.with_dir(t.default_state(block), "facing", ctx.horizontal_direction().opposite()))
}

/// `CarvedPumpkinBlock.getStateForPlacement(context)`
fn carved_pumpkin_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    Some(t.with_dir(t.default_state(block), "facing", ctx.horizontal_direction().opposite()))
}

// ---------------------------------------------------------------------------------------------
// DriedGhastBlock
// ---------------------------------------------------------------------------------------------

/// `DriedGhastBlock.getStateForPlacement(context)`: `super` (default state) + WATERLOGGED + FACING.
fn dried_ghast_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let is_water_source = lv.fluid_is_water(ctx.clicked_pos());
    let state = t.with_bool(t.default_state(block), "waterlogged", is_water_source);
    Some(t.with_dir(state, "facing", ctx.horizontal_direction().opposite()))
}

/// `DriedGhastBlock.updateShape(...)`: ticks only, then `super` (no change).
fn dried_ghast_update_shape(_lv: &Lv, state: u16, _pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    state
}

/// `DriedGhastBlock.setPlacedBy(...)`: `super` (nothing) and a placement sound (not modelled).
fn dried_ghast_set_placed_by(_c: &mut Client, _pos: BlockPos, _state: u16, _stack: &ItemStack) {}

// ---------------------------------------------------------------------------------------------
// BellBlock
// ---------------------------------------------------------------------------------------------

/// `BellBlock.getConnectedDirection(state)` (private static)
fn bell_connected_direction(lv: &Lv, state: u16) -> Direction {
    let t = lv.t;
    match t.prop(state, "attachment") {
        Some("floor") => Direction::Up,
        Some("ceiling") => Direction::Down,
        _ => t.get_dir(state, "facing").opposite(),
    }
}

/// `FaceAttachedHorizontalDirectionalBlock.canAttach(level, pos, direction)`
fn face_attached_can_attach(lv: &Lv, pos: BlockPos, direction: Direction) -> bool {
    let relative = pos.relative(direction);
    lv.face_sturdy(relative, direction.opposite(), SupportType::Full)
}

/// `BellBlock.canSurvive(state, level, pos)`
fn bell_can_survive(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let connection_dir = bell_connected_direction(lv, state).opposite();
    if connection_dir == Direction::Up {
        lv.can_support_center(pos.above(), Direction::Down)
    } else {
        face_attached_can_attach(lv, pos, connection_dir)
    }
}

/// `BellBlock.getStateForPlacement(context)`
fn bell_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let clicked_face = ctx.clicked_face();
    let pos = ctx.clicked_pos();
    let axis = clicked_face.axis();
    if axis == Axis::Y {
        let attachment = if clicked_face == Direction::Down { "ceiling" } else { "floor" };
        let state = t.with(t.default_state(block), "attachment", attachment);
        let state = t.with_dir(state, "facing", ctx.horizontal_direction());
        if can_survive(lv, state, pos) {
            return Some(state);
        }
    } else {
        let double_attached = (axis == Axis::X
            && lv.face_sturdy(pos.relative(Direction::West), Direction::East, SupportType::Full)
            && lv.face_sturdy(pos.relative(Direction::East), Direction::West, SupportType::Full))
            || (axis == Axis::Z
                && lv.face_sturdy(pos.relative(Direction::North), Direction::South, SupportType::Full)
                && lv.face_sturdy(pos.relative(Direction::South), Direction::North, SupportType::Full));
        let attachment = if double_attached { "double_wall" } else { "single_wall" };
        let state = t.with_dir(t.default_state(block), "facing", clicked_face.opposite());
        let mut state = t.with(state, "attachment", attachment);
        if can_survive(lv, state, ctx.clicked_pos()) {
            return Some(state);
        }
        let can_attach_below = lv.face_sturdy(pos.below(), Direction::Up, SupportType::Full);
        state = t.with(state, "attachment", if can_attach_below { "floor" } else { "ceiling" });
        if can_survive(lv, state, ctx.clicked_pos()) {
            return Some(state);
        }
    }
    None
}

/// `BellBlock.updateShape(...)`
fn bell_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, neighbour_pos: BlockPos, neighbour_state: u16) -> u16 {
    let t = lv.t;
    let attachment = t.prop(state, "attachment");
    let facing = t.get_dir(state, "facing");
    let connected_direction = bell_connected_direction(lv, state).opposite();
    if connected_direction == direction && !can_survive(lv, state, pos) && attachment != Some("double_wall") {
        return t.air;
    }
    if direction.axis() == facing.axis() {
        if attachment == Some("double_wall") && !t.face_sturdy(neighbour_state, direction, SupportType::Full) {
            let state = t.with(state, "attachment", "single_wall");
            return t.with_dir(state, "facing", direction.opposite());
        }
        if attachment == Some("single_wall")
            && connected_direction.opposite() == direction
            && t.face_sturdy(neighbour_state, facing, SupportType::Full)
        {
            return t.with(state, "attachment", "double_wall");
        }
    }
    state
}

/// `BellBlock.isProperHit(state, clickedDirection, clickY)` (private). `0.8124F` is a float constant
/// that Java widens to double for the comparison.
fn bell_is_proper_hit(t: &Table, state: u16, clicked_direction: Direction, click_y: f64) -> bool {
    if clicked_direction.axis() != Axis::Y && !(click_y > 0.8124f32 as f64) {
        let facing = t.get_dir(state, "facing");
        match t.prop(state, "attachment") {
            Some("floor") => facing.axis() == clicked_direction.axis(),
            Some("single_wall") | Some("double_wall") => facing.axis() != clicked_direction.axis(),
            Some("ceiling") => true,
            _ => false,
        }
    } else {
        false
    }
}

/// `BellBlock.useWithoutItem(state, level, pos, player, hitResult)`: `onHit(..., true)` gives
/// SUCCESS on a proper hit. Ringing itself (`attemptToRing`) only runs on the server.
fn bell_use_without_item(c: &mut Client, state: u16, hit: &UseHit) -> IResult {
    let t = Table::get(c.v);
    let click_y = hit.location.y - hit.pos.y as f64;
    if bell_is_proper_hit(t, state, hit.direction, click_y) {
        IResult::SUCCESS
    } else {
        IResult::Pass
    }
}

// ---------------------------------------------------------------------------------------------
// BonemealableBlock.isValidBonemealTarget (client side; the shared helpers are in plants.rs)
// ---------------------------------------------------------------------------------------------

/// `GrassBlock.isValidBonemealTarget(level, pos, state)`: `getBlockState(pos.above()).isAir() && isInsideBuildHeight(pos.above())`.
fn grass_is_valid_bonemeal_target(lv: &Lv, _state: u16, pos: BlockPos) -> bool {
    air_above_in_build_height(lv, pos)
}

/// `NyliumBlock.isValidBonemealTarget(level, pos, state)`: the same test as `GrassBlock`.
fn nylium_is_valid_bonemeal_target(lv: &Lv, _state: u16, pos: BlockPos) -> bool {
    air_above_in_build_height(lv, pos)
}

/// `NetherrackBlock.isValidBonemealTarget(level, pos, state)`: the block above propagates skylight
/// down, and some block of `BlockTags.NYLIUM` is in the 3x3x3 box around `pos`
/// (`BlockPos.betweenClosed(pos - 1, pos + 1)`).
fn netherrack_is_valid_bonemeal_target(lv: &Lv, _state: u16, pos: BlockPos) -> bool {
    if !lv.t.flags(lv.get(pos.above())).propagates_skylight_down() {
        return false;
    }
    (-1..=1).any(|dx| (-1..=1).any(|dy| (-1..=1).any(|dz| lv.in_tag(lv.get(pos.offset(dx, dy, dz)), "nylium"))))
}

/// `RootedDirtBlock.isValidBonemealTarget(level, pos, state)`: `getBlockState(pos.below()).isAir() && isInsideBuildHeight(pos.below())`.
fn rooted_dirt_is_valid_bonemeal_target(lv: &Lv, _state: u16, pos: BlockPos) -> bool {
    let below = pos.below();
    lv.t.is_air(lv.get(below)) && inside_build_height(lv, below)
}

/// `ShortDryGrassBlock.isValidBonemealTarget(level, pos, state)`: true; 26.1.2 instead needs air
/// above in build height.
fn short_dry_grass_is_valid_bonemeal_target(lv: &Lv, _state: u16, pos: BlockPos) -> bool {
    if lv.v() == Version::V26_1 {
        air_above_in_build_height(lv, pos)
    } else {
        true
    }
}

/// `TallDryGrassBlock.isValidBonemealTarget(level, pos, state)`:
/// `hasSpreadableNeighbourPos(level, pos, SHORT_DRY_GRASS.defaultBlockState())`; 26.1.2 also needs
/// air above in build height.
fn tall_dry_grass_is_valid_bonemeal_target(lv: &Lv, _state: u16, pos: BlockPos) -> bool {
    let spreadable = has_spreadable_neighbour_pos(lv, pos, lv.t.default_of("minecraft:short_dry_grass"));
    if lv.v() == Version::V26_1 {
        spreadable && air_above_in_build_height(lv, pos)
    } else {
        spreadable
    }
}

/// `TallGrassBlock.getGrownBlock(state)`: `Blocks.LARGE_FERN` for a fern, else `Blocks.TALL_GRASS`.
fn tall_grass_grown_block(lv: &Lv, state: u16) -> &'static str {
    if lv.t.is_block(state, "minecraft:fern") {
        "minecraft:large_fern"
    } else {
        "minecraft:tall_grass"
    }
}

/// `TallGrassBlock.isValidBonemealTarget(level, pos, state)`: `getGrownBlock(state).defaultBlockState()
/// .canSurvive(level, pos) && level.isEmptyBlock(pos.above()) && level.isInsideBuildHeight(pos.above())`.
fn tall_grass_is_valid_bonemeal_target(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let grown = lv.t.default_of(tall_grass_grown_block(lv, state));
    can_survive(lv, grown, pos) && lv.t.is_air(lv.get(pos.above())) && inside_build_height(lv, pos.above())
}

/// `MangroveLeavesBlock.isValidBonemealTarget(level, pos, state)`: `getBlockState(pos.below()).isAir()`.
fn mangrove_leaves_is_valid_bonemeal_target(lv: &Lv, _state: u16, pos: BlockPos) -> bool {
    lv.t.is_air(lv.get(pos.below()))
}
