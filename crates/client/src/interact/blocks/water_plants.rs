//! Batch "water_plants" (ported from ref/src/26.2/net/minecraft/world/level/block): DoublePlantBlock TallSeagrassBlock SmallDripleafBlock PitcherCropBlock BigDripleafBlock BigDripleafStemBlock GrowingPlantBlock GrowingPlantHeadBlock GrowingPlantBodyBlock KelpBlock CaveVinesBlock CaveVinesPlantBlock SeagrassBlock SeaPickleBlock BaseCoralPlantTypeBlock BaseCoralWallFanBlock CoralBlock CoralFanBlock CoralPlantBlock CoralWallFanBlock.
//!
//! Parent classes that are not in this batch (`VegetationBlock`, `Block`, `HorizontalDirectionalBlock`,
//! `BaseCoralFanBlock`) are ported here only where a method of this batch calls them with `super`:
//! `VegetationBlock.canSurvive` / `updateShape` become private helpers below, and
//! `VegetationBlock.mayPlaceOn` is `plants::vegetation_may_place_on`. Java's virtual `mayPlaceOn`
//! and `isValidBonemealTarget` are registered on each class (`may_place_on`, `is_valid_bonemeal_target`
//! fields). `canAttachTo`, `getHeadBlock` / `getBodyBlock` and the `updateBodyAfterConvertedFromHead`
//! family have no field in `BlockClass`, so they are dispatched here by the Java class name of the
//! plant (`Lv::class`), listing every class of this batch that overrides them.
//!
//! Client side only: `scheduleTick`, `level.isClientSide()` guards, sounds and random ticks are
//! skipped (a comment marks each place). `SEAM` marks the framework gaps: no level random and no
//! light levels.

use super::plants::{fluid_empty, fluid_in_tag, inside_build_height, vegetation_may_place_on};
use super::{may_place_on, BlockClass, Lv, UseHit};
use crate::client::Client;
use crate::interact::level;
use crate::interact::place::PlaceCtx;
use crate::interact::result::IResult;
use crate::interact::world::Table;
use golem::data::SupportType;
use golem_math::direction::Axis;
use golem_math::{BlockPos, Direction};
use golem_proto::item::ItemStack;

pub(super) const CLASSES: &[BlockClass] = &[
    BlockClass {
        name: "DoublePlantBlock",
        get_state_for_placement: Some(double_plant_get_state_for_placement),
        can_survive: Some(double_plant_can_survive),
        update_shape: Some(double_plant_update_shape),
        set_placed_by: Some(double_plant_set_placed_by),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "TallSeagrassBlock",
        get_state_for_placement: Some(tall_seagrass_get_state_for_placement),
        can_survive: Some(tall_seagrass_can_survive),
        may_place_on: Some(tall_seagrass_may_place_on),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "SmallDripleafBlock",
        get_state_for_placement: Some(small_dripleaf_get_state_for_placement),
        can_survive: Some(small_dripleaf_can_survive),
        update_shape: Some(small_dripleaf_update_shape),
        set_placed_by: Some(small_dripleaf_set_placed_by),
        may_place_on: Some(small_dripleaf_may_place_on),
        is_valid_bonemeal_target: Some(small_dripleaf_is_valid_bonemeal_target),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "PitcherCropBlock",
        get_state_for_placement: Some(pitcher_get_state_for_placement),
        can_be_replaced: Some(pitcher_can_be_replaced),
        can_survive: Some(pitcher_can_survive),
        update_shape: Some(pitcher_update_shape),
        set_placed_by: Some(pitcher_set_placed_by),
        may_place_on: Some(pitcher_may_place_on),
        is_valid_bonemeal_target: Some(pitcher_is_valid_bonemeal_target),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "BigDripleafBlock",
        get_state_for_placement: Some(big_dripleaf_get_state_for_placement),
        can_survive: Some(big_dripleaf_can_survive),
        update_shape: Some(big_dripleaf_update_shape),
        is_valid_bonemeal_target: Some(big_dripleaf_is_valid_bonemeal_target),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "BigDripleafStemBlock",
        can_survive: Some(big_dripleaf_stem_can_survive),
        update_shape: Some(big_dripleaf_stem_update_shape),
        is_valid_bonemeal_target: Some(big_dripleaf_stem_is_valid_bonemeal_target),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "GrowingPlantBlock",
        get_state_for_placement: Some(growing_get_state_for_placement),
        can_survive: Some(growing_can_survive),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "GrowingPlantHeadBlock",
        update_shape: Some(head_update_shape),
        is_valid_bonemeal_target: Some(growing_head_is_valid_bonemeal_target),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "GrowingPlantBodyBlock",
        can_be_replaced: Some(body_can_be_replaced),
        update_shape: Some(body_update_shape),
        is_valid_bonemeal_target: Some(growing_body_is_valid_bonemeal_target),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "KelpBlock",
        get_state_for_placement: Some(kelp_get_state_for_placement),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "CaveVinesBlock",
        use_without_item: Some(cave_vines_use_without_item),
        is_valid_bonemeal_target: Some(cave_vines_is_valid_bonemeal_target),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "CaveVinesPlantBlock",
        use_without_item: Some(cave_vines_use_without_item),
        is_valid_bonemeal_target: Some(cave_vines_is_valid_bonemeal_target),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "SeagrassBlock",
        get_state_for_placement: Some(seagrass_get_state_for_placement),
        update_shape: Some(seagrass_update_shape),
        may_place_on: Some(seagrass_may_place_on),
        is_valid_bonemeal_target: Some(seagrass_is_valid_bonemeal_target),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "SeaPickleBlock",
        get_state_for_placement: Some(sea_pickle_get_state_for_placement),
        can_be_replaced: Some(sea_pickle_can_be_replaced),
        can_survive: Some(sea_pickle_can_survive),
        update_shape: Some(sea_pickle_update_shape),
        may_place_on: Some(sea_pickle_may_place_on),
        is_valid_bonemeal_target: Some(sea_pickle_is_valid_bonemeal_target),
        ..BlockClass::EMPTY
    },
    BlockClass { name: "LilyPadBlock", may_place_on: Some(lily_pad_may_place_on), ..BlockClass::EMPTY },
    BlockClass {
        name: "BaseCoralPlantTypeBlock",
        get_state_for_placement: Some(base_coral_plant_get_state_for_placement),
        can_survive: Some(base_coral_plant_can_survive),
        update_shape: Some(base_coral_plant_update_shape_method),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "BaseCoralWallFanBlock",
        get_state_for_placement: Some(base_coral_wall_fan_get_state_for_placement),
        can_survive: Some(base_coral_wall_fan_can_survive),
        update_shape: Some(base_coral_wall_fan_update_shape_method),
        ..BlockClass::EMPTY
    },
    BlockClass { name: "CoralBlock", get_state_for_placement: Some(coral_get_state_for_placement), update_shape: Some(coral_update_shape), ..BlockClass::EMPTY },
    BlockClass { name: "CoralFanBlock", update_shape: Some(coral_fan_update_shape), ..BlockClass::EMPTY },
    BlockClass { name: "CoralPlantBlock", update_shape: Some(coral_plant_update_shape), ..BlockClass::EMPTY },
    BlockClass { name: "CoralWallFanBlock", update_shape: Some(coral_wall_fan_update_shape), ..BlockClass::EMPTY },
];

const WATERLOGGED: &str = "waterlogged";

/// `Blocks.X` by registry name.
fn bid(t: &Table, name: &str) -> u32 {
    t.block_id(name).unwrap_or_else(|| panic!("unknown block {name}"))
}

/// `state.is(block)` for a block id: `state.getBlock() == block`.
fn is_block_id(t: &Table, s: u16, block: u32) -> bool {
    t.block_of(s) == block
}

/// `state.getValue(HALF) == DoubleBlockHalf.UPPER`
fn is_upper(t: &Table, s: u16) -> bool {
    t.prop_is(s, "half", "upper")
}

/// `state.getValue(HALF) == DoubleBlockHalf.LOWER`
fn is_lower(t: &Table, s: u16) -> bool {
    t.prop_is(s, "half", "lower")
}

/// `fluidState.isSourceOfType(Fluids.WATER)` of the fluid state `s`.
fn is_source_of_water(t: &Table, s: u16) -> bool {
    t.fluid_is_water(s) && t.fluid(s).is_source()
}

/// `fluidState.is(FluidTags.WATER) && fluidState.isFull()` of the fluid state `s`.
fn water_tag_full(t: &Table, s: u16) -> bool {
    t.fluid_in_water_tag(s) && t.fluid(s).amount == 8
}

/// `state.isFaceSturdy(level, pos, UP)` (SupportType.FULL) for a state `s`.
fn face_up_sturdy(t: &Table, s: u16) -> bool {
    t.face_sturdy(s, Direction::Up, SupportType::Full)
}

/// `Block.withPropertiesOf(state)` for the block `target`: its default state with every property
/// that `source` has and `target` also has copied over.
fn with_properties_of(t: &Table, target: u32, source: u16) -> u16 {
    let mut result = t.default_state(target);
    let src_block = t.d.state_block(source as u32);
    for p in t.d.block_props(src_block) {
        if t.has_prop(result, &p.name) {
            if let Some(v) = t.prop(source, &p.name) {
                result = t.with(result, &p.name, v);
            }
        }
    }
    result
}

/// `DoublePlantBlock.copyWaterloggedFrom(level, pos, state)`
fn copy_waterlogged_from(lv: &Lv, pos: BlockPos, s: u16) -> u16 {
    if lv.t.has_prop(s, WATERLOGGED) {
        lv.t.with_bool(s, WATERLOGGED, lv.is_water_at(pos))
    } else {
        s
    }
}

// ---------------------------------------------------------------------------------------------
// VegetationBlock (parent of DoublePlantBlock and SeagrassBlock; ported here as helpers)
// ---------------------------------------------------------------------------------------------

// mayPlaceOn overrides of this batch (`this.mayPlaceOn(support, level, supportPos)`, dispatched by
// `blocks::may_place_on`; `support` is the block below at `support_pos`).

/// `TallSeagrassBlock.mayPlaceOn(state, level, pos)`: `state.isFaceSturdy(level, pos, UP) && !state.is(CANNOT_SUPPORT_SEAGRASS)`
fn tall_seagrass_may_place_on(lv: &Lv, _this_state: u16, support: u16, _support_pos: BlockPos) -> bool {
    face_up_sturdy(lv.t, support) && !lv.in_tag(support, "cannot_support_seagrass")
}

/// `SeagrassBlock.mayPlaceOn(state, level, pos)`: the same test as `TallSeagrassBlock`.
fn seagrass_may_place_on(lv: &Lv, _this_state: u16, support: u16, _support_pos: BlockPos) -> bool {
    face_up_sturdy(lv.t, support) && !lv.in_tag(support, "cannot_support_seagrass")
}

/// `SmallDripleafBlock.mayPlaceOn(state, level, pos)`: `state.is(SUPPORTS_SMALL_DRIPLEAF) ||
/// level.getFluidState(pos.above()).isSourceOfType(WATER) && super.mayPlaceOn(state, level, pos)`
fn small_dripleaf_may_place_on(lv: &Lv, this_state: u16, support: u16, support_pos: BlockPos) -> bool {
    lv.in_tag(support, "supports_small_dripleaf")
        || is_source_of_water(lv.t, lv.get(support_pos.above())) && vegetation_may_place_on(lv, this_state, support, support_pos)
}

/// `PitcherCropBlock.mayPlaceOn(state, level, pos)`: `state.is(BlockTags.SUPPORTS_CROPS)`.
fn pitcher_may_place_on(lv: &Lv, _this_state: u16, support: u16, _support_pos: BlockPos) -> bool {
    lv.in_tag(support, "supports_crops")
}

/// `SeaPickleBlock.mayPlaceOn(state, level, pos)`: `!state.getCollisionShape(level, pos).getFaceShape(UP).isEmpty() || state.isFaceSturdy(level, pos, UP)`
fn sea_pickle_may_place_on(lv: &Lv, _this_state: u16, support: u16, _support_pos: BlockPos) -> bool {
    has_face_up_shape(lv.t, support) || face_up_sturdy(lv.t, support)
}

/// `LilyPadBlock.mayPlaceOn(state, level, pos)`: `(level.getFluidState(pos).is(SUPPORTS_LILY_PAD) ||
/// state.is(SUPPORTS_LILY_PAD)) && level.getFluidState(pos.above()).is(Fluids.EMPTY)`
fn lily_pad_may_place_on(lv: &Lv, _this_state: u16, support: u16, support_pos: BlockPos) -> bool {
    (fluid_in_tag(lv, lv.get(support_pos), "supports_lily_pad") || lv.in_tag(support, "supports_lily_pad"))
        && fluid_empty(lv.t, lv.get(support_pos.above()))
}

/// `!getCollisionShape(...).getFaceShape(UP).isEmpty()`: the collision shape reaches the top
/// face of its block (approximated by the shape's maximum y).
fn has_face_up_shape(t: &Table, s: u16) -> bool {
    let shape = t.collision(s);
    !shape.is_empty() && shape.max(Axis::Y) >= 1.0
}

/// `VegetationBlock.canSurvive(state, level, pos)`
fn vegetation_can_survive(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let below = pos.below();
    may_place_on(lv, state, lv.get(below), below)
}

/// `VegetationBlock.updateShape(...)`: `!state.canSurvive(level, pos) ? AIR : super.updateShape(...)`
fn vegetation_update_shape(lv: &Lv, state: u16, pos: BlockPos) -> u16 {
    if !super::can_survive(lv, state, pos) {
        lv.t.air
    } else {
        state
    }
}

// ---------------------------------------------------------------------------------------------
// BonemealableBlock.isValidBonemealTarget (client side; the shared helpers are in plants.rs)
// ---------------------------------------------------------------------------------------------

/// `BigDripleafBlock.canReplace(oldState)` (private static): air, water or a small dripleaf.
fn big_dripleaf_can_replace(t: &Table, s: u16) -> bool {
    t.is_air(s) || t.is_block(s, "minecraft:water") || t.is_block(s, "minecraft:small_dripleaf")
}

/// `BigDripleafBlock.canGrowInto(level, pos)` (static): `level.isInsideBuildHeight(pos) && canReplace(state)`.
fn big_dripleaf_can_grow_into(lv: &Lv, pos: BlockPos) -> bool {
    inside_build_height(lv, pos) && big_dripleaf_can_replace(lv.t, lv.get(pos))
}

/// `BigDripleafBlock.isValidBonemealTarget(level, pos, state)`: `canGrowInto(level, pos.above())`.
fn big_dripleaf_is_valid_bonemeal_target(lv: &Lv, _state: u16, pos: BlockPos) -> bool {
    big_dripleaf_can_grow_into(lv, pos.above())
}

/// `BigDripleafStemBlock.isValidBonemealTarget(level, pos, state)`: `BlockUtil.getTopConnectedBlock`
/// up the stem to a big dripleaf, whose above `canPlaceAt` (= `canGrowInto`).
fn big_dripleaf_stem_is_valid_bonemeal_target(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let head = bid(lv.t, "minecraft:big_dripleaf");
    get_top_connected_block(lv, pos, lv.t.block_of(state), Direction::Up, head)
        .is_some_and(|head_pos| big_dripleaf_can_grow_into(lv, head_pos.above()))
}

/// `BlockUtil.getTopConnectedBlock(level, pos, bodyBlock, growthDirection, headBlock)`: walk from
/// `pos` along `dir` while the block is `body`; the stop position if that block is `head`.
fn get_top_connected_block(lv: &Lv, pos: BlockPos, body: u32, dir: Direction, head: u32) -> Option<BlockPos> {
    let mut forward = pos.relative(dir);
    let mut state = lv.get(forward);
    while lv.t.block_of(state) == body {
        forward = forward.relative(dir);
        state = lv.get(forward);
    }
    (lv.t.block_of(state) == head).then_some(forward)
}

/// `GrowingPlantHeadBlock.canGrowInto(state)` (abstract; overridden per head class): `KelpBlock`
/// grows into water; the cave vines and the nether vines grow into air (`NetherVines.isValidGrowthState`).
/// `head_class` is the Java class name of the head.
fn head_can_grow_into(t: &Table, head_class: &str, s: u16) -> bool {
    match head_class {
        "KelpBlock" => t.is_block(s, "minecraft:water"),
        _ => t.is_air(s),
    }
}

/// `GrowingPlantHeadBlock.isValidBonemealTarget(level, pos, state)`: `growthPos = pos.relative(growthDirection)`
/// with `canGrowInto(growthPos) && isInsideBuildHeight(growthPos)`.
fn growing_head_is_valid_bonemeal_target(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let t = lv.t;
    let class = t.class(state);
    let growth_pos = pos.relative(growth(class).dir);
    head_can_grow_into(t, class, lv.get(growth_pos)) && inside_build_height(lv, growth_pos)
}

/// `GrowingPlantBodyBlock.isValidBonemealTarget(level, pos, state)`: the head of the column
/// (`getHeadPos`), then `getHeadBlock().canGrowInto(growthPos) && isInsideBuildHeight(growthPos)`.
fn growing_body_is_valid_bonemeal_target(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let t = lv.t;
    let g = growth_of_state(t, state);
    let Some(head_pos) = get_top_connected_block(lv, pos, t.block_of(state), g.dir, bid(t, g.head)) else {
        return false;
    };
    let growth_pos = head_pos.relative(g.dir);
    head_can_grow_into(t, t.class(t.default_of(g.head)), lv.get(growth_pos)) && inside_build_height(lv, growth_pos)
}

/// `CaveVinesBlock` and `CaveVinesPlantBlock.isValidBonemealTarget(level, pos, state)`: `!state.getValue(BERRIES)`.
fn cave_vines_is_valid_bonemeal_target(lv: &Lv, state: u16, _pos: BlockPos) -> bool {
    !lv.t.get_bool(state, "berries")
}

/// `SeagrassBlock.isValidBonemealTarget(level, pos, state)`: `level.getBlockState(pos.above()).is(Blocks.WATER)`.
fn seagrass_is_valid_bonemeal_target(lv: &Lv, _state: u16, pos: BlockPos) -> bool {
    lv.t.is_block(lv.get(pos.above()), "minecraft:water")
}

/// `SeaPickleBlock.isValidBonemealTarget(level, pos, state)`: `!isDead(state) && below is CORAL_BLOCKS`;
/// `isDead` is "not waterlogged".
fn sea_pickle_is_valid_bonemeal_target(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    lv.t.get_bool(state, WATERLOGGED) && lv.in_tag(lv.get(pos.below()), "coral_blocks")
}

/// `SmallDripleafBlock.isValidBonemealTarget(level, pos, state)`: true.
fn small_dripleaf_is_valid_bonemeal_target(_lv: &Lv, _state: u16, _pos: BlockPos) -> bool {
    true
}

/// `PitcherCropBlock.isValidBonemealTarget(level, pos, state)`: `getLowerHalf(level, pos, state)`
/// then `canGrow(level, lowerPos, lowerState, age + 1)`. `PitcherCropBlock.isMaxAge` is `age >= 4`.
fn pitcher_is_valid_bonemeal_target(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let t = lv.t;
    let is_pitcher_lower = |s: u16| t.is_block(s, "minecraft:pitcher_crop") && is_lower(t, s);
    // getLowerHalf: this block when it is the lower half, else the block below when that is
    let lower = if is_pitcher_lower(state) {
        Some((pos, state))
    } else {
        let below = pos.below();
        let below_state = lv.get(below);
        is_pitcher_lower(below_state).then_some((below, below_state))
    };
    let Some((lower_pos, lower_state)) = lower else {
        return false;
    };
    // canGrow(level, lowerPos, lowerState, newAge)
    let age = t.get_int(lower_state, "age");
    let new_age = age + 1;
    let is_max_age = age >= 4;
    let can_grow_into_top = new_age < 3 || pitcher_can_grow_into(lv, lower_pos.above());
    !is_max_age && sufficient_light(lv, lower_pos) && inside_build_height(lv, lower_pos.above()) && can_grow_into_top
}

/// `PitcherCropBlock.canGrowInto(level, pos)` (static): air or a pitcher crop.
fn pitcher_can_grow_into(lv: &Lv, pos: BlockPos) -> bool {
    let s = lv.get(pos);
    lv.t.is_air(s) || lv.t.is_block(s, "minecraft:pitcher_crop")
}

// ---------------------------------------------------------------------------------------------
// DoublePlantBlock
// ---------------------------------------------------------------------------------------------

/// `DoublePlantBlock.getStateForPlacement(context)`
fn double_plant_get_state_for_placement_helper(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let pos = ctx.clicked_pos();
    if pos.y < lv.max_y() && super::can_be_replaced(lv, lv.get(pos.above()), ctx) {
        // super.getStateForPlacement(context): BlockBehaviour's defaultBlockState()
        Some(lv.t.default_state(block))
    } else {
        None
    }
}

/// `DoublePlantBlock.getStateForPlacement(context)`
fn double_plant_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    double_plant_get_state_for_placement_helper(lv, block, ctx)
}

/// `DoublePlantBlock.canSurvive(state, level, pos)`
fn double_plant_can_survive(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let t = lv.t;
    if !is_upper(t, state) {
        return vegetation_can_survive(lv, state, pos);
    }
    let below = lv.get(pos.below());
    t.same_block(below, state) && is_lower(t, below)
}

/// `DoublePlantBlock.updateShape(...)`
fn double_plant_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, _neighbour_pos: BlockPos, neighbour_state: u16) -> u16 {
    let t = lv.t;
    let lower = is_lower(t, state);
    if direction.axis() != Axis::Y
        || lower != (direction == Direction::Up)
        || t.same_block(neighbour_state, state) && t.prop(neighbour_state, "half") != t.prop(state, "half")
    {
        if lower && direction == Direction::Down && !super::can_survive(lv, state, pos) {
            t.air
        } else {
            // super.updateShape: VegetationBlock.updateShape
            vegetation_update_shape(lv, state, pos)
        }
    } else {
        t.air
    }
}

/// `DoublePlantBlock.setPlacedBy(level, pos, state, by, itemStack)`: places the upper half.
fn double_plant_set_placed_by(c: &mut Client, pos: BlockPos, state: u16, _stack: &ItemStack) {
    let above = pos.above();
    let new_state = {
        let Some(lv) = Lv::new(c) else { return };
        let block = lv.t.block_of(state);
        let upper = lv.t.with(lv.t.default_state(block), "half", "upper");
        copy_waterlogged_from(&lv, above, upper)
    };
    level::set_block(c, above, new_state, 3);
}

// ---------------------------------------------------------------------------------------------
// TallSeagrassBlock
// ---------------------------------------------------------------------------------------------

/// `TallSeagrassBlock.getStateForPlacement(context)`
fn tall_seagrass_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let state = double_plant_get_state_for_placement_helper(lv, block, ctx)?;
    let fluid_state = lv.get(ctx.clicked_pos().above());
    if water_tag_full(lv.t, fluid_state) {
        Some(state)
    } else {
        None
    }
}

/// `TallSeagrassBlock.canSurvive(state, level, pos)`
fn tall_seagrass_can_survive(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let t = lv.t;
    if is_upper(t, state) {
        let below = lv.get(pos.below());
        t.same_block(below, state) && is_lower(t, below)
    } else {
        let fluid_state = lv.get(pos);
        double_plant_can_survive(lv, state, pos) && water_tag_full(t, fluid_state)
    }
}

// ---------------------------------------------------------------------------------------------
// SmallDripleafBlock
// ---------------------------------------------------------------------------------------------

/// `SmallDripleafBlock.getStateForPlacement(context)`
fn small_dripleaf_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let state = double_plant_get_state_for_placement_helper(lv, block, ctx)?;
    let facing = lv.t.with_dir(state, "facing", ctx.horizontal_direction().opposite());
    Some(copy_waterlogged_from(lv, ctx.clicked_pos(), facing))
}

/// `SmallDripleafBlock.canSurvive(state, level, pos)`
fn small_dripleaf_can_survive(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    if is_upper(lv.t, state) {
        return double_plant_can_survive(lv, state, pos);
    }
    let below_pos = pos.below();
    may_place_on(lv, state, lv.get(below_pos), below_pos)
}

/// `SmallDripleafBlock.updateShape(...)`: a `scheduleTick` for the water when waterlogged (server
/// only, skipped), then `super.updateShape`.
fn small_dripleaf_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, neighbour_pos: BlockPos, neighbour_state: u16) -> u16 {
    double_plant_update_shape(lv, state, pos, direction, neighbour_pos, neighbour_state)
}

/// `SmallDripleafBlock.setPlacedBy(...)`: the whole body is under `if (!level.isClientSide())`, so
/// the client does nothing. (Without this entry DoublePlantBlock's would place an upper half.)
fn small_dripleaf_set_placed_by(_c: &mut Client, _pos: BlockPos, _state: u16, _stack: &ItemStack) {}

// ---------------------------------------------------------------------------------------------
// PitcherCropBlock
// ---------------------------------------------------------------------------------------------

/// `PitcherCropBlock.getStateForPlacement(context)`: `this.defaultBlockState()`.
fn pitcher_get_state_for_placement(lv: &Lv, block: u32, _ctx: &PlaceCtx) -> Option<u16> {
    Some(lv.t.default_state(block))
}

/// `PitcherCropBlock.canBeReplaced(state, context)`: never.
fn pitcher_can_be_replaced(_lv: &Lv, _state: u16, _ctx: &PlaceCtx) -> bool {
    false
}

/// `PitcherCropBlock.canSurvive(state, level, pos)`
fn pitcher_can_survive(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let lower = lv.t.is_block(state, "minecraft:pitcher_crop") && is_lower(lv.t, state);
    if lower && !sufficient_light(lv, pos) {
        false
    } else {
        double_plant_can_survive(lv, state, pos)
    }
}

/// `CropBlock.hasSufficientLight(level, pos)`: `level.getRawBrightness(pos, 0) >= 8`.
fn sufficient_light(lv: &Lv, pos: BlockPos) -> bool {
    lv.raw_brightness(pos, 0) >= 8
}

/// `PitcherCropBlock.updateShape(...)`
fn pitcher_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, neighbour_pos: BlockPos, neighbour_state: u16) -> u16 {
    let t = lv.t;
    // isDouble(age): age >= 3
    if t.get_int(state, "age") >= 3 {
        double_plant_update_shape(lv, state, pos, direction, neighbour_pos, neighbour_state)
    } else if super::can_survive(lv, state, pos) {
        state
    } else {
        t.air
    }
}

/// `PitcherCropBlock.setPlacedBy(...)`: empty body.
fn pitcher_set_placed_by(_c: &mut Client, _pos: BlockPos, _state: u16, _stack: &ItemStack) {}

// ---------------------------------------------------------------------------------------------
// BigDripleafBlock / BigDripleafStemBlock
// ---------------------------------------------------------------------------------------------

/// `BigDripleafBlock.getStateForPlacement(context)`
fn big_dripleaf_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let clicked = ctx.clicked_pos();
    let below = lv.get(clicked.below());
    let fluid_state = lv.get(clicked);
    let below_is_dripleaf_part = t.is_block(below, "minecraft:big_dripleaf") || t.is_block(below, "minecraft:big_dripleaf_stem");
    let facing = if below_is_dripleaf_part { t.get_dir(below, "facing") } else { ctx.horizontal_direction().opposite() };
    let state = t.with_bool(t.default_state(block), WATERLOGGED, is_source_of_water(t, fluid_state));
    Some(t.with_dir(state, "facing", facing))
}

/// `BigDripleafBlock.canSurvive(state, level, pos)`
fn big_dripleaf_can_survive(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let t = lv.t;
    let below = lv.get(pos.below());
    t.same_block(below, state) || t.is_block(below, "minecraft:big_dripleaf_stem") || lv.in_tag(below, "supports_big_dripleaf")
}

/// `BigDripleafBlock.updateShape(...)`
fn big_dripleaf_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, _neighbour_pos: BlockPos, neighbour_state: u16) -> u16 {
    let t = lv.t;
    if direction == Direction::Down && !super::can_survive(lv, state, pos) {
        return t.air;
    }
    // waterlogged: ticks.scheduleTick(water), server only
    if direction == Direction::Up && t.same_block(neighbour_state, state) {
        with_properties_of(t, bid(t, "minecraft:big_dripleaf_stem"), state)
    } else {
        // super.updateShape: BlockBehaviour's, the state unchanged
        state
    }
}

/// `BigDripleafStemBlock.canSurvive(state, level, pos)`
fn big_dripleaf_stem_can_survive(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let t = lv.t;
    let below = lv.get(pos.below());
    let above = lv.get(pos.above());
    (t.same_block(below, state) || lv.in_tag(below, "supports_big_dripleaf")) && (t.same_block(above, state) || t.is_block(above, "minecraft:big_dripleaf"))
}

/// `BigDripleafStemBlock.updateShape(...)`: its `scheduleTick` calls are server only (skipped), so
/// the result is the state `super.updateShape` returns, unchanged.
fn big_dripleaf_stem_update_shape(_lv: &Lv, state: u16, _pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    state
}

// ---------------------------------------------------------------------------------------------
// GrowingPlantBlock (abstract) and its head / body families
// ---------------------------------------------------------------------------------------------

/// The fields and virtual getters of a `GrowingPlantBlock` subclass.
#[derive(Clone, Copy)]
struct Growth {
    /// `growthDirection`
    dir: Direction,
    /// `getHeadBlock()`
    head: &'static str,
    /// `getBodyBlock()`
    body: &'static str,
}

/// The growth data of a `GrowingPlantBlock` family, by the Java class name of the block.
fn growth(class: &str) -> Growth {
    match class {
        "KelpBlock" | "KelpPlantBlock" => Growth { dir: Direction::Up, head: "minecraft:kelp", body: "minecraft:kelp_plant" },
        "CaveVinesBlock" | "CaveVinesPlantBlock" => Growth { dir: Direction::Down, head: "minecraft:cave_vines", body: "minecraft:cave_vines_plant" },
        "TwistingVinesBlock" | "TwistingVinesPlantBlock" => {
            Growth { dir: Direction::Up, head: "minecraft:twisting_vines", body: "minecraft:twisting_vines_plant" }
        }
        "WeepingVinesBlock" | "WeepingVinesPlantBlock" => {
            Growth { dir: Direction::Down, head: "minecraft:weeping_vines", body: "minecraft:weeping_vines_plant" }
        }
        _ => panic!("{class} is not a GrowingPlantBlock"),
    }
}

/// `growth` of the class of the state `s` (`this`).
fn growth_of_state(t: &Table, s: u16) -> Growth {
    growth(t.class(s))
}

/// `growth` of the class of the block id `block`.
fn growth_of_block(t: &Table, block: u32) -> Growth {
    growth(t.class(t.default_state(block)))
}

/// `GrowingPlantBlock.canAttachTo(state)` (virtual): KelpBlock and KelpPlantBlock refuse
/// `CANNOT_SUPPORT_KELP`; the others accept everything.
fn can_attach_to(lv: &Lv, class: &str, s: u16) -> bool {
    match class {
        "KelpBlock" | "KelpPlantBlock" => !lv.in_tag(s, "cannot_support_kelp"),
        _ => true,
    }
}

/// `GrowingPlantHeadBlock.updateBodyAfterConvertedFromHead(headState, bodyState)` (virtual):
/// `CaveVinesBlock` copies the berries.
fn body_after_head(t: &Table, class: &str, head: u16, body: u16) -> u16 {
    match class {
        "CaveVinesBlock" => t.with_bool(body, "berries", t.get_bool(head, "berries")),
        _ => body,
    }
}

/// `GrowingPlantBodyBlock.updateHeadAfterConvertedFromBody(bodyState, headState)` (virtual):
/// `CaveVinesPlantBlock` copies the berries.
fn head_after_body(t: &Table, class: &str, body: u16, head: u16) -> u16 {
    match class {
        "CaveVinesPlantBlock" => t.with_bool(head, "berries", t.get_bool(body, "berries")),
        _ => head,
    }
}

/// `GrowingPlantHeadBlock.getStateForPlacement(RandomSource)` (and the base class default
/// `defaultBlockState()`). The head draws its age with `random.nextInt(25)`; the level random is
/// not modelled (SEAM random), so the age is the default state's (0).
fn growing_state_for_placement_random(t: &Table, block: u32) -> u16 {
    t.default_state(block)
}

/// `GrowingPlantBlock.getStateForPlacement(context)`
fn growing_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let g = growth_of_block(t, block);
    let head = bid(t, g.head);
    let body = bid(t, g.body);
    let growth_direction_state = lv.get(ctx.clicked_pos().relative(g.dir));
    if !is_block_id(t, growth_direction_state, head) && !is_block_id(t, growth_direction_state, body) {
        Some(growing_state_for_placement_random(t, block))
    } else {
        Some(t.default_state(body))
    }
}

/// `GrowingPlantBlock.canSurvive(state, level, pos)`
fn growing_can_survive(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let t = lv.t;
    let class = t.class(state);
    let g = growth(class);
    let attached_to_pos = pos.relative(g.dir.opposite());
    let attached_to = lv.get(attached_to_pos);
    if !can_attach_to(lv, class, attached_to) {
        return false;
    }
    is_block_id(t, attached_to, bid(t, g.head)) || is_block_id(t, attached_to, bid(t, g.body)) || t.face_sturdy(attached_to, g.dir, SupportType::Full)
}

/// `GrowingPlantHeadBlock.updateShape(...)`
fn head_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, neighbour_pos: BlockPos, neighbour_state: u16) -> u16 {
    let t = lv.t;
    let class = t.class(state);
    let g = growth(class);
    let this = t.block_of(state);
    let body = bid(t, g.body);
    if direction == g.dir.opposite() {
        // `!state.canSurvive`: ticks.scheduleTick(pos, this, 1) (server only, skipped); falls through
        if super::can_survive(lv, state, pos) {
            let neighbour_in_growth_direction = lv.get(pos.relative(g.dir));
            if is_block_id(t, neighbour_in_growth_direction, this) || is_block_id(t, neighbour_in_growth_direction, body) {
                return body_after_head(t, class, state, t.default_state(body));
            }
        }
    }
    if direction != g.dir || !is_block_id(t, neighbour_state, this) && !is_block_id(t, neighbour_state, body) {
        // scheduleFluidTicks: ticks.scheduleTick(water), server only; super.updateShape: state unchanged
        state
    } else {
        body_after_head(t, class, state, t.default_state(body))
    }
}

/// `GrowingPlantBodyBlock.canBeReplaced(state, context)`
fn body_can_be_replaced(lv: &Lv, state: u16, ctx: &PlaceCtx) -> bool {
    let t = lv.t;
    let result = super::can_be_replaced_default(lv, state, ctx);
    let head = bid(t, growth_of_state(t, state).head);
    if result && super::item_is_block_item(t, &ctx.item, head) {
        false
    } else {
        result
    }
}

/// `GrowingPlantBodyBlock.updateShape(...)`
fn body_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, neighbour_pos: BlockPos, neighbour_state: u16) -> u16 {
    let _ = (pos, neighbour_pos);
    let t = lv.t;
    let class = t.class(state);
    let g = growth(class);
    let this = t.block_of(state);
    let head = bid(t, g.head);
    // `directionToNeighbour == opposite && !canSurvive`: ticks.scheduleTick(pos, this, 1), server only
    if direction == g.dir && !is_block_id(t, neighbour_state, this) && !is_block_id(t, neighbour_state, head) {
        let head_state = growing_state_for_placement_random(t, head);
        return head_after_body(t, class, state, head_state);
    }
    // scheduleFluidTicks: server only; super.updateShape: state unchanged
    state
}

/// `KelpBlock.getStateForPlacement(context)`
fn kelp_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let fluid_state = lv.get(ctx.clicked_pos());
    if water_tag_full(lv.t, fluid_state) {
        growing_get_state_for_placement(lv, block, ctx)
    } else {
        None
    }
}

/// `CaveVines.use(player, state, level, pos)` on the client: SUCCESS when there are berries (the
/// pick happens on the server), PASS otherwise. Used by CaveVinesBlock and CaveVinesPlantBlock.
fn cave_vines_use_without_item(c: &mut Client, state: u16, _hit: &UseHit) -> IResult {
    let t = Table::get(c.v);
    if t.get_bool(state, "berries") {
        IResult::SUCCESS
    } else {
        IResult::Pass
    }
}

// ---------------------------------------------------------------------------------------------
// SeagrassBlock / SeaPickleBlock
// ---------------------------------------------------------------------------------------------

/// `SeagrassBlock.getStateForPlacement(context)`
fn seagrass_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let fluid_state = lv.get(ctx.clicked_pos());
    if water_tag_full(lv.t, fluid_state) {
        Some(lv.t.default_state(block))
    } else {
        None
    }
}

/// `SeagrassBlock.updateShape(...)`: `super.updateShape`, then `scheduleTick` for water when the
/// result is not air (server only, skipped).
fn seagrass_update_shape(lv: &Lv, state: u16, pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    vegetation_update_shape(lv, state, pos)
}

/// `SeaPickleBlock.getStateForPlacement(context)`
fn sea_pickle_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let clicked = ctx.clicked_pos();
    let state = lv.get(clicked);
    if is_block_id(t, state, block) {
        let pickles = (t.get_int(state, "pickles") + 1).min(4);
        return Some(t.with_int(state, "pickles", pickles));
    }
    let is_water_source = t.fluid_is_water(lv.get(clicked));
    Some(t.with_bool(t.default_state(block), WATERLOGGED, is_water_source))
}

/// `SeaPickleBlock.canBeReplaced(state, context)`
fn sea_pickle_can_be_replaced(lv: &Lv, state: u16, ctx: &PlaceCtx) -> bool {
    let t = lv.t;
    if !ctx.is_secondary_use_active() && super::item_is_block_item(t, &ctx.item, t.block_of(state)) && t.get_int(state, "pickles") < 4 {
        true
    } else {
        super::can_be_replaced_default(lv, state, ctx)
    }
}

/// `SeaPickleBlock.canSurvive(state, level, pos)`
fn sea_pickle_can_survive(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let below = pos.below();
    may_place_on(lv, state, lv.get(below), below)
}

/// `SeaPickleBlock.updateShape(...)`
fn sea_pickle_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, neighbour_pos: BlockPos, neighbour_state: u16) -> u16 {
    let _ = (direction, neighbour_pos, neighbour_state);
    if !super::can_survive(lv, state, pos) {
        return lv.t.air;
    }
    // waterlogged: ticks.scheduleTick(water), server only
    vegetation_update_shape(lv, state, pos)
}

// ---------------------------------------------------------------------------------------------
// BaseCoralPlantTypeBlock and its subclasses
// ---------------------------------------------------------------------------------------------

/// `BaseCoralPlantTypeBlock.getStateForPlacement(context)`
fn base_coral_plant_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    Some(base_coral_plant_state(lv, block, ctx))
}

/// The body of `BaseCoralPlantTypeBlock.getStateForPlacement(context)` (used by the wall fan through `super`).
fn base_coral_plant_state(lv: &Lv, block: u32, ctx: &PlaceCtx) -> u16 {
    let t = lv.t;
    let fluid_state = lv.get(ctx.clicked_pos());
    t.with_bool(t.default_state(block), WATERLOGGED, water_tag_full(t, fluid_state))
}

/// `BaseCoralPlantTypeBlock.canSurvive(state, level, pos)`
fn base_coral_plant_can_survive(lv: &Lv, _state: u16, pos: BlockPos) -> bool {
    lv.face_sturdy(pos.below(), Direction::Up, SupportType::Full)
}

/// `BaseCoralPlantTypeBlock.updateShape(...)`. The `tryScheduleDieTick` of the fan / coral
/// subclasses only schedules a tick (server only, skipped).
fn base_coral_plant_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction) -> u16 {
    // waterlogged: ticks.scheduleTick(water), server only
    if direction == Direction::Down && !super::can_survive(lv, state, pos) {
        lv.t.air
    } else {
        state
    }
}

/// `BaseCoralPlantTypeBlock.updateShape(...)` as the block's own method.
fn base_coral_plant_update_shape_method(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    base_coral_plant_update_shape(lv, state, pos, direction)
}

/// `BaseCoralWallFanBlock.getStateForPlacement(context)`
fn base_coral_wall_fan_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let mut state = base_coral_plant_state(lv, block, ctx);
    let pos = ctx.clicked_pos();
    for direction in ctx.nearest_looking_directions() {
        if direction.axis().is_horizontal() {
            state = t.with_dir(state, "facing", direction.opposite());
            if super::can_survive(lv, state, pos) {
                return Some(state);
            }
        }
    }
    None
}

/// `BaseCoralWallFanBlock.canSurvive(state, level, pos)`
fn base_coral_wall_fan_can_survive(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let facing = lv.t.get_dir(state, "facing");
    let relative_pos = pos.relative(facing.opposite());
    lv.face_sturdy(relative_pos, facing, SupportType::Full)
}

/// `BaseCoralWallFanBlock.updateShape(...)`
fn base_coral_wall_fan_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction) -> u16 {
    let t = lv.t;
    // waterlogged: ticks.scheduleTick(water), server only
    if direction.opposite() == t.get_dir(state, "facing") && !super::can_survive(lv, state, pos) {
        t.air
    } else {
        state
    }
}

/// `BaseCoralWallFanBlock.updateShape(...)` as the block's own method.
fn base_coral_wall_fan_update_shape_method(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    base_coral_wall_fan_update_shape(lv, state, pos, direction)
}

/// `CoralBlock.getStateForPlacement(context)`: the `scheduleTick` for a block without water is
/// server only (skipped); the state is the default.
fn coral_get_state_for_placement(lv: &Lv, block: u32, _ctx: &PlaceCtx) -> Option<u16> {
    Some(lv.t.default_state(block))
}

/// `CoralBlock.updateShape(...)`: a `scheduleTick` when there is no water (server only), then
/// `super.updateShape`: the state unchanged.
fn coral_update_shape(_lv: &Lv, state: u16, _pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    state
}

/// `CoralFanBlock.updateShape(...)`
fn coral_fan_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    // `directionToNeighbour == DOWN && !canSurvive` returns AIR; tryScheduleDieTick is server only
    if direction == Direction::Down && !super::can_survive(lv, state, pos) {
        return lv.t.air;
    }
    base_coral_plant_update_shape(lv, state, pos, direction)
}

/// `CoralPlantBlock.updateShape(...)`
fn coral_plant_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    // identical to CoralFanBlock.updateShape (the same `super` is BaseCoralPlantTypeBlock)
    if direction == Direction::Down && !super::can_survive(lv, state, pos) {
        return lv.t.air;
    }
    base_coral_plant_update_shape(lv, state, pos, direction)
}

/// `CoralWallFanBlock.updateShape(...)`
fn coral_wall_fan_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    let t = lv.t;
    // `directionToNeighbour.getOpposite() == FACING && !canSurvive` returns AIR
    if direction.opposite() == t.get_dir(state, "facing") && !super::can_survive(lv, state, pos) {
        return t.air;
    }
    // waterlogged schedule and tryScheduleDieTick: server only
    base_coral_wall_fan_update_shape(lv, state, pos, direction)
}
