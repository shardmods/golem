//! Batch "plants" (ported from ref/src/26.2/net/minecraft/world/level/block): VegetationBlock CropBlock MushroomBlock AttachedStemBlock BambooSaplingBlock BambooStalkBlock CactusBlock SugarCaneBlock SporeBlossomBlock HangingMossBlock HangingRootsBlock FrogspawnBlock SweetBerryBushBlock CocoaBlock ChorusFlowerBlock ChorusPlantBlock MangrovePropaguleBlock MangroveRootsBlock FlowerBedBlock LeafLitterBlock.
//!
//! `VegetationBlock.mayPlaceOn` is a virtual method: every plant class that overrides it registers
//! `may_place_on` (see the "mayPlaceOn" section), and `blocks::may_place_on` dispatches it. The
//! `BonemealableBlock.isValidBonemealTarget` overrides of this batch's classes are registered the
//! same way (see the "BonemealableBlock" section).

use super::{can_be_replaced_default, can_survive, item_is_block_item, may_place_on, BlockClass, Lv, UseHit};
use crate::client::Client;
use crate::interact::hand::Hand;
use crate::interact::items;
use crate::interact::place::PlaceCtx;
use crate::interact::result::IResult;
use crate::interact::world::{dir_name, Table};
use golem::data::SupportType;
use golem_math::{BlockPos, Direction};
use golem_proto::item::ItemStack;
use golem_proto::Version;

pub(super) const CLASSES: &[BlockClass] = &[
    BlockClass {
        name: "VegetationBlock",
        can_survive: Some(vegetation_can_survive),
        update_shape: Some(vegetation_update_shape),
        may_place_on: Some(vegetation_may_place_on),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "CropBlock",
        can_survive: Some(crop_can_survive),
        may_place_on: Some(crop_may_place_on),
        is_valid_bonemeal_target: Some(crop_is_valid_bonemeal_target),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "MushroomBlock",
        can_survive: Some(mushroom_can_survive),
        may_place_on: Some(mushroom_may_place_on),
        is_valid_bonemeal_target: Some(mushroom_is_valid_bonemeal_target),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "AttachedStemBlock",
        update_shape: Some(attached_stem_update_shape),
        may_place_on: Some(plant_support_tag_may_place_on),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "BambooSaplingBlock",
        can_survive: Some(bamboo_can_survive),
        update_shape: Some(bamboo_sapling_update_shape),
        is_valid_bonemeal_target: Some(bamboo_sapling_is_valid_bonemeal_target),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "BambooStalkBlock",
        get_state_for_placement: Some(bamboo_stalk_get_state_for_placement),
        can_survive: Some(bamboo_can_survive),
        update_shape: Some(bamboo_stalk_update_shape),
        is_valid_bonemeal_target: Some(bamboo_stalk_is_valid_bonemeal_target),
        ..BlockClass::EMPTY
    },
    BlockClass { name: "CactusBlock", can_survive: Some(cactus_can_survive), update_shape: Some(cactus_update_shape), ..BlockClass::EMPTY },
    BlockClass { name: "SugarCaneBlock", can_survive: Some(sugar_cane_can_survive), update_shape: Some(sugar_cane_update_shape), ..BlockClass::EMPTY },
    BlockClass { name: "SporeBlossomBlock", can_survive: Some(spore_blossom_can_survive), update_shape: Some(spore_blossom_update_shape), ..BlockClass::EMPTY },
    BlockClass {
        name: "HangingMossBlock",
        can_survive: Some(hanging_moss_can_survive),
        update_shape: Some(hanging_moss_update_shape),
        is_valid_bonemeal_target: Some(hanging_moss_is_valid_bonemeal_target),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "HangingRootsBlock",
        get_state_for_placement: Some(hanging_roots_get_state_for_placement),
        can_survive: Some(hanging_roots_can_survive),
        update_shape: Some(hanging_roots_update_shape),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "FrogspawnBlock",
        can_survive: Some(frogspawn_can_survive),
        update_shape: Some(frogspawn_update_shape),
        may_place_on: Some(frogspawn_may_place_on_entry),
        ..BlockClass::EMPTY
    },
    // 26.3 (new): ShelfMushroomBlock extends HorizontalDirectionalBlock
    BlockClass {
        name: "ShelfMushroomBlock",
        get_state_for_placement: Some(shelf_mushroom_get_state_for_placement),
        can_survive: Some(shelf_mushroom_can_survive),
        update_shape: Some(shelf_mushroom_update_shape),
        is_valid_bonemeal_target: Some(shelf_mushroom_is_valid_bonemeal_target),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "SweetBerryBushBlock",
        use_without_item: Some(sweet_berry_use_without_item),
        use_item_on: Some(sweet_berry_use_item_on),
        is_valid_bonemeal_target: Some(sweet_berry_is_valid_bonemeal_target),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "CocoaBlock",
        get_state_for_placement: Some(cocoa_get_state_for_placement),
        can_survive: Some(cocoa_can_survive),
        update_shape: Some(cocoa_update_shape),
        is_valid_bonemeal_target: Some(cocoa_is_valid_bonemeal_target),
        ..BlockClass::EMPTY
    },
    BlockClass { name: "ChorusFlowerBlock", can_survive: Some(chorus_flower_can_survive), update_shape: Some(chorus_flower_update_shape), ..BlockClass::EMPTY },
    BlockClass {
        name: "ChorusPlantBlock",
        get_state_for_placement: Some(chorus_plant_get_state_for_placement),
        can_survive: Some(chorus_plant_can_survive),
        update_shape: Some(chorus_plant_update_shape),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "MangrovePropaguleBlock",
        get_state_for_placement: Some(mangrove_propagule_get_state_for_placement),
        can_survive: Some(mangrove_propagule_can_survive),
        update_shape: Some(mangrove_propagule_update_shape),
        may_place_on: Some(mangrove_propagule_may_place_on),
        is_valid_bonemeal_target: Some(mangrove_propagule_is_valid_bonemeal_target),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "MangroveRootsBlock",
        get_state_for_placement: Some(mangrove_roots_get_state_for_placement),
        update_shape: Some(mangrove_roots_update_shape),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "FlowerBedBlock",
        get_state_for_placement: Some(flower_bed_get_state_for_placement),
        can_be_replaced: Some(flower_bed_can_be_replaced),
        is_valid_bonemeal_target: Some(flower_bed_is_valid_bonemeal_target),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "LeafLitterBlock",
        get_state_for_placement: Some(leaf_litter_get_state_for_placement),
        can_be_replaced: Some(leaf_litter_can_be_replaced),
        can_survive: Some(leaf_litter_can_survive),
        ..BlockClass::EMPTY
    },
    // Classes that declare mayPlaceOn or isValidBonemealTarget and had no entry before.
    BlockClass { name: "AzaleaBlock", may_place_on: Some(azalea_may_place_on), is_valid_bonemeal_target: Some(azalea_is_valid_bonemeal_target), ..BlockClass::EMPTY },
    BlockClass { name: "BonemealableFeaturePlacerBlock", is_valid_bonemeal_target: Some(feature_placer_is_valid_bonemeal_target), ..BlockClass::EMPTY },
    BlockClass { name: "BushBlock", is_valid_bonemeal_target: Some(bush_is_valid_bonemeal_target), ..BlockClass::EMPTY },
    BlockClass { name: "FireflyBushBlock", is_valid_bonemeal_target: Some(bush_is_valid_bonemeal_target), ..BlockClass::EMPTY },
    BlockClass { name: "TallFlowerBlock", is_valid_bonemeal_target: Some(tall_flower_is_valid_bonemeal_target), ..BlockClass::EMPTY },
    BlockClass { name: "DryVegetationBlock", may_place_on: Some(dry_vegetation_may_place_on), ..BlockClass::EMPTY },
    BlockClass { name: "CactusFlowerBlock", may_place_on: Some(cactus_flower_may_place_on), ..BlockClass::EMPTY },
    BlockClass {
        name: "NetherFungusBlock",
        may_place_on: Some(plant_support_tag_may_place_on),
        is_valid_bonemeal_target: Some(nether_fungus_is_valid_bonemeal_target),
        ..BlockClass::EMPTY
    },
    BlockClass { name: "NetherRootsBlock", may_place_on: Some(plant_support_tag_may_place_on), ..BlockClass::EMPTY },
    BlockClass { name: "NetherSproutsBlock", may_place_on: Some(nether_sprouts_may_place_on), ..BlockClass::EMPTY },
    BlockClass { name: "NetherWartBlock", may_place_on: Some(nether_wart_may_place_on), ..BlockClass::EMPTY },
    BlockClass { name: "SaplingBlock", is_valid_bonemeal_target: Some(sapling_is_valid_bonemeal_target), ..BlockClass::EMPTY },
    BlockClass {
        name: "StemBlock",
        may_place_on: Some(plant_support_tag_may_place_on),
        is_valid_bonemeal_target: Some(stem_is_valid_bonemeal_target),
        ..BlockClass::EMPTY
    },
    BlockClass { name: "WitherRoseBlock", may_place_on: Some(wither_rose_may_place_on), ..BlockClass::EMPTY },
];

// ---------------------------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------------------------

/// The four `Direction.Plane.HORIZONTAL` directions.
const HORIZONTAL: [Direction; 4] = [Direction::North, Direction::East, Direction::South, Direction::West];

/// `state.getFluidState().isEmpty()` / `.is(Fluids.EMPTY)`
pub(super) fn fluid_empty(t: &Table, state: u16) -> bool {
    t.fluid_name(state) == "minecraft:empty"
}

/// `level.getFluidState(pos).is(FluidTags.<tag>)` for a server fluid tag (`tag` without namespace).
pub(super) fn fluid_in_tag(lv: &Lv, state: u16, tag: &str) -> bool {
    lv.c.tags.contains(lv.v(), "fluid", tag, lv.t.fluid(state).fluid as u32)
}

/// `BlockState.setValue(name, v)` when the block has the property (`trySetValue`).
fn try_with_bool(t: &Table, state: u16, name: &str, v: bool) -> u16 {
    if t.has_prop(state, name) {
        t.with_bool(state, name, v)
    } else {
        state
    }
}

/// `BlockState.trySetValue(property, v)` for an integer property.
fn try_with_int(t: &Table, state: u16, name: &str, v: i32) -> u16 {
    if t.has_prop(state, name) {
        t.with_int(state, name, v)
    } else {
        state
    }
}

/// `level.getRawBrightness(pos, 0)` (interact/light.rs)
fn raw_brightness(lv: &Lv, pos: BlockPos) -> i32 {
    lv.raw_brightness(pos, 0)
}


// ---------------------------------------------------------------------------------------------
// VegetationBlock and mayPlaceOn dispatch
// ---------------------------------------------------------------------------------------------

/// `VegetationBlock.canSurvive(state, level, pos)`:
/// `mayPlaceOn(level.getBlockState(below), level, below)`
fn vegetation_can_survive(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let below = pos.below();
    may_place_on(lv, state, lv.get(below), below)
}

/// `VegetationBlock.updateShape(...)`: `!state.canSurvive(level, pos) ? AIR : super.updateShape(...)`
/// (`Block.updateShape` returns the state unchanged).
fn vegetation_update_shape(lv: &Lv, state: u16, pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    if !can_survive(lv, state, pos) {
        lv.t.air
    } else {
        state
    }
}

// ---------------------------------------------------------------------------------------------
// mayPlaceOn: `this.mayPlaceOn(support, level, supportPos)`, a virtual call on the plant `this`
// (the block of `this_state`); `support` is the state at `support_pos`, the block below the plant.
// `blocks::may_place_on` dispatches it to the registered override.
// ---------------------------------------------------------------------------------------------

/// `VegetationBlock.mayPlaceOn(state, level, pos)`: `state.is(BlockTags.SUPPORTS_VEGETATION)`.
pub(super) fn vegetation_may_place_on(lv: &Lv, _this_state: u16, support: u16, _support_pos: BlockPos) -> bool {
    lv.in_tag(support, "supports_vegetation")
}

/// `CropBlock.mayPlaceOn(state, level, pos)`: `state.is(BlockTags.SUPPORTS_CROPS)`.
fn crop_may_place_on(lv: &Lv, _this_state: u16, support: u16, _support_pos: BlockPos) -> bool {
    lv.in_tag(support, "supports_crops")
}

/// `MushroomBlock.mayPlaceOn(state, level, pos)`: `state.isSolidRender()`.
fn mushroom_may_place_on(lv: &Lv, _this_state: u16, support: u16, _support_pos: BlockPos) -> bool {
    lv.t.flags(support).is_solid_render()
}

/// `AttachedStemBlock`, `StemBlock`, `NetherRootsBlock` and `NetherFungusBlock.mayPlaceOn(state,
/// level, pos)`: `state.is(this.supportBlocks)`. The support tag is a constructor argument
/// (Blocks.java), so it is keyed here by the plant's block name ([`instance_support_tag`]).
fn plant_support_tag_may_place_on(lv: &Lv, this_state: u16, support: u16, _support_pos: BlockPos) -> bool {
    lv.in_tag(support, instance_support_tag(lv.t.d.state_block(this_state as u32).name))
}

/// `AzaleaBlock.mayPlaceOn(state, level, pos)`: `state.is(BlockTags.SUPPORTS_AZALEA)`.
fn azalea_may_place_on(lv: &Lv, _this_state: u16, support: u16, _support_pos: BlockPos) -> bool {
    lv.in_tag(support, "supports_azalea")
}

/// `CactusFlowerBlock.mayPlaceOn(state, level, pos)`: the support is overridable or has a sturdy
/// centre on its top face (`level.getBlockState(pos)` is the support).
fn cactus_flower_may_place_on(lv: &Lv, _this_state: u16, support: u16, _support_pos: BlockPos) -> bool {
    lv.in_tag(support, "support_override_cactus_flower") || lv.t.face_sturdy(support, Direction::Up, SupportType::Center)
}

/// `DryVegetationBlock.mayPlaceOn(state, level, pos)`: `state.is(BlockTags.SUPPORTS_DRY_VEGETATION)`.
fn dry_vegetation_may_place_on(lv: &Lv, _this_state: u16, support: u16, _support_pos: BlockPos) -> bool {
    lv.in_tag(support, "supports_dry_vegetation")
}

/// `NetherSproutsBlock.mayPlaceOn(state, level, pos)`: `state.is(BlockTags.SUPPORTS_NETHER_SPROUTS)`.
fn nether_sprouts_may_place_on(lv: &Lv, _this_state: u16, support: u16, _support_pos: BlockPos) -> bool {
    lv.in_tag(support, "supports_nether_sprouts")
}

/// `NetherWartBlock.mayPlaceOn(state, level, pos)`: `state.is(BlockTags.SUPPORTS_NETHER_WART)`.
fn nether_wart_may_place_on(lv: &Lv, _this_state: u16, support: u16, _support_pos: BlockPos) -> bool {
    lv.in_tag(support, "supports_nether_wart")
}

/// `WitherRoseBlock.mayPlaceOn(state, level, pos)`: `state.is(BlockTags.SUPPORTS_WITHER_ROSE)`.
fn wither_rose_may_place_on(lv: &Lv, _this_state: u16, support: u16, _support_pos: BlockPos) -> bool {
    lv.in_tag(support, "supports_wither_rose")
}

/// `MangrovePropaguleBlock.mayPlaceOn(state, level, pos)`: `state.is(BlockTags.SUPPORTS_MANGROVE_PROPAGULE)`.
fn mangrove_propagule_may_place_on(lv: &Lv, _this_state: u16, support: u16, _support_pos: BlockPos) -> bool {
    lv.in_tag(support, "supports_mangrove_propagule")
}

/// `FrogspawnBlock.mayPlaceOn(level, pos)` (private static, not virtual: `canSurvive` calls it
/// directly). Registered so that the class has its entry like every declaring class; the
/// support is at `support_pos`.
fn frogspawn_may_place_on_entry(lv: &Lv, _this_state: u16, _support: u16, support_pos: BlockPos) -> bool {
    frogspawn_may_place_on(lv, support_pos)
}

/// `StemBlock.stemSupportBlocks` / `AttachedStemBlock.supportBlocks` / the fungus and roots
/// `supportBlocks`, by block name (Blocks.java). Unknown names support nothing.
fn instance_support_tag(name: &str) -> &'static str {
    match name {
        "minecraft:attached_pumpkin_stem" | "minecraft:pumpkin_stem" => "supports_pumpkin_stem",
        "minecraft:attached_melon_stem" | "minecraft:melon_stem" => "supports_melon_stem",
        "minecraft:warped_fungus" => "supports_warped_fungus",
        "minecraft:crimson_fungus" => "supports_crimson_fungus",
        "minecraft:warped_roots" => "supports_warped_roots",
        "minecraft:crimson_roots" => "supports_crimson_roots",
        _ => "",
    }
}

// ---------------------------------------------------------------------------------------------
// CropBlock, MushroomBlock
// ---------------------------------------------------------------------------------------------

/// `CropBlock.canSurvive(state, level, pos)`: `hasSufficientLight(level, pos) && super.canSurvive(...)`
/// with `hasSufficientLight` = `getRawBrightness(pos, 0) >= 8`.
fn crop_can_survive(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    raw_brightness(lv, pos) >= 8 && vegetation_can_survive(lv, state, pos)
}

/// `MushroomBlock.canSurvive(state, level, pos)`
fn mushroom_can_survive(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let below_pos = pos.below();
    let below = lv.get(below_pos);
    if lv.in_tag(below, "overrides_mushroom_light_requirement") {
        true
    } else {
        raw_brightness(lv, pos) < 13 && may_place_on(lv, state, below, below_pos)
    }
}

// ---------------------------------------------------------------------------------------------
// AttachedStemBlock
// ---------------------------------------------------------------------------------------------

/// `AttachedStemBlock.updateShape(...)`: a fruit that is not on the facing side turns the stem into
/// the plain stem (age 7); otherwise `super.updateShape` (VegetationBlock).
fn attached_stem_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, neighbour_pos: BlockPos, neighbour_state: u16) -> u16 {
    let t = lv.t;
    let (stem, fruit) = match t.d.state_block(state as u32).name {
        "minecraft:attached_pumpkin_stem" => ("minecraft:pumpkin_stem", "minecraft:pumpkin"),
        "minecraft:attached_melon_stem" => ("minecraft:melon_stem", "minecraft:melon"),
        _ => return vegetation_update_shape(lv, state, pos, direction, neighbour_pos, neighbour_state),
    };
    if !t.is_block(neighbour_state, fruit) && direction == t.get_dir(state, "facing") {
        // stem.get().defaultBlockState().trySetValue(StemBlock.AGE, 7)
        return try_with_int(t, t.default_of(stem), "age", 7);
    }
    vegetation_update_shape(lv, state, pos, direction, neighbour_pos, neighbour_state)
}

// ---------------------------------------------------------------------------------------------
// Bamboo
// ---------------------------------------------------------------------------------------------

/// `BambooSaplingBlock.canSurvive` and `BambooStalkBlock.canSurvive`: the block below supports bamboo.
fn bamboo_can_survive(lv: &Lv, _state: u16, pos: BlockPos) -> bool {
    lv.in_tag(lv.get(pos.below()), "supports_bamboo")
}

/// `BambooSaplingBlock.updateShape(...)`
fn bamboo_sapling_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, _neighbour_pos: BlockPos, neighbour_state: u16) -> u16 {
    let t = lv.t;
    if !can_survive(lv, state, pos) {
        t.air
    } else if direction == Direction::Up && t.is_block(neighbour_state, "minecraft:bamboo") {
        t.default_of("minecraft:bamboo")
    } else {
        state
    }
}

/// `BambooStalkBlock.getStateForPlacement(context)`
fn bamboo_stalk_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let pos = ctx.clicked_pos();
    if !fluid_empty(t, lv.get(pos)) {
        return None;
    }
    let below_state = lv.get(pos.below());
    if !lv.in_tag(below_state, "supports_bamboo") {
        return None;
    }
    let default = t.default_state(block);
    if t.is_block(below_state, "minecraft:bamboo_sapling") {
        return Some(t.with_int(default, "age", 0));
    }
    if t.is_block(below_state, "minecraft:bamboo") {
        let age = if t.get_int(below_state, "age") > 0 { 1 } else { 0 };
        return Some(t.with_int(default, "age", age));
    }
    let above_state = lv.get(pos.above());
    if t.is_block(above_state, "minecraft:bamboo") {
        Some(t.with_int(default, "age", t.get_int(above_state, "age")))
    } else {
        Some(t.default_of("minecraft:bamboo_sapling"))
    }
}

/// `BambooStalkBlock.updateShape(...)`: the scheduled tick is server-side; a taller bamboo above
/// with a higher age cycles this stalk's age.
fn bamboo_stalk_update_shape(lv: &Lv, state: u16, _pos: BlockPos, direction: Direction, _neighbour_pos: BlockPos, neighbour_state: u16) -> u16 {
    let t = lv.t;
    if direction == Direction::Up && t.is_block(neighbour_state, "minecraft:bamboo") && t.get_int(neighbour_state, "age") > t.get_int(state, "age") {
        t.cycle(state, "age")
    } else {
        state
    }
}

// ---------------------------------------------------------------------------------------------
// Cactus, sugar cane
// ---------------------------------------------------------------------------------------------

/// `CactusBlock.canSurvive(state, level, pos)`
fn cactus_can_survive(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let t = lv.t;
    for d in HORIZONTAL {
        let neighbour = pos.relative(d);
        if t.flags(lv.get(neighbour)).is_solid() || t.fluid_in_lava_tag(lv.get(neighbour)) {
            return false;
        }
    }
    let below = lv.get(pos.below());
    (t.same_block(below, state) || lv.in_tag(below, "supports_cactus")) && !t.flags(lv.get(pos.above())).is_liquid()
}

/// `CactusBlock.updateShape(...)`: the scheduled tick is server-side; `super.updateShape` keeps the state.
fn cactus_update_shape(_lv: &Lv, state: u16, _pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    state
}

/// `SugarCaneBlock.canSurvive(state, level, pos)`
fn sugar_cane_can_survive(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let t = lv.t;
    let state_below = lv.get(pos.below());
    if t.same_block(state_below, state) {
        return true;
    }
    if lv.in_tag(state_below, "supports_sugar_cane") {
        let below = pos.below();
        for d in HORIZONTAL {
            let neighbour = below.relative(d);
            if fluid_in_tag(lv, lv.get(neighbour), "supports_sugar_cane_adjacently") || lv.in_tag(lv.get(neighbour), "supports_sugar_cane_adjacently") {
                return true;
            }
        }
    }
    false
}

/// `SugarCaneBlock.updateShape(...)`: the scheduled tick is server-side; `super.updateShape` keeps the state.
fn sugar_cane_update_shape(_lv: &Lv, state: u16, _pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    state
}

// ---------------------------------------------------------------------------------------------
// Spore blossom, hanging moss, hanging roots, frogspawn
// ---------------------------------------------------------------------------------------------

/// `SporeBlossomBlock.canSurvive(state, level, pos)`
fn spore_blossom_can_survive(lv: &Lv, _state: u16, pos: BlockPos) -> bool {
    lv.can_support_center(pos.above(), Direction::Down) && !lv.is_water_at(pos)
}

/// `SporeBlossomBlock.updateShape(...)`
fn spore_blossom_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    if direction == Direction::Up && !can_survive(lv, state, pos) {
        lv.t.air
    } else {
        state
    }
}

/// `MultifaceBlock.canAttachTo(level, direction, neighbourPos, neighbourState)`
fn multiface_can_attach_to(lv: &Lv, direction: Direction, neighbour_pos: BlockPos, neighbour_state: u16) -> bool {
    let _ = neighbour_pos;
    crate::interact::world::multiface_can_attach_to(lv.t, direction, neighbour_state)
}

/// `HangingMossBlock.canStayAtPosition(level, pos)` for the moss block `block`.
fn hanging_moss_can_stay(lv: &Lv, block: u32, pos: BlockPos) -> bool {
    let neighbour_pos = pos.relative(Direction::Up);
    let neighbour = lv.get(neighbour_pos);
    multiface_can_attach_to(lv, Direction::Up, neighbour_pos, neighbour) || lv.t.block_of(neighbour) == block
}

/// `HangingMossBlock.canSurvive(state, level, pos)`
fn hanging_moss_can_survive(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    hanging_moss_can_stay(lv, lv.t.block_of(state), pos)
}

/// `HangingMossBlock.updateShape(...)`: the tip flag says whether the moss below is not moss.
fn hanging_moss_update_shape(lv: &Lv, state: u16, pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    let t = lv.t;
    let block = t.block_of(state);
    let not_moss_below = t.block_of(lv.get(pos.below())) != block;
    t.with_bool(state, "tip", not_moss_below)
}

/// `HangingRootsBlock.getStateForPlacement(context)`: `super` (the default state) waterlogged
/// when the clicked position holds water.
fn hanging_roots_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let state = t.default_state(block);
    Some(t.with_bool(state, "waterlogged", lv.fluid_is_water(ctx.clicked_pos())))
}

/// `HangingRootsBlock.canSurvive(state, level, pos)`
fn hanging_roots_can_survive(lv: &Lv, _state: u16, pos: BlockPos) -> bool {
    let attached_to = pos.above();
    lv.face_sturdy(attached_to, Direction::Down, SupportType::Full)
}

/// `HangingRootsBlock.updateShape(...)`: the water tick is server-side.
fn hanging_roots_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    if direction == Direction::Up && !can_survive(lv, state, pos) {
        return lv.t.air;
    }
    state
}

/// `FrogspawnBlock.mayPlaceOn(level, pos)` (private static): water or the frogspawn tag below, with
/// no fluid above.
fn frogspawn_may_place_on(lv: &Lv, pos: BlockPos) -> bool {
    let at = lv.get(pos);
    (fluid_in_tag(lv, at, "supports_frogspawn") || lv.in_tag(at, "supports_frogspawn")) && fluid_empty(lv.t, lv.get(pos.above()))
}

/// `FrogspawnBlock.canSurvive(state, level, pos)`
fn frogspawn_can_survive(lv: &Lv, _state: u16, pos: BlockPos) -> bool {
    frogspawn_may_place_on(lv, pos.below())
}

/// `FrogspawnBlock.updateShape(...)`
fn frogspawn_update_shape(lv: &Lv, state: u16, pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    if !can_survive(lv, state, pos) {
        lv.t.air
    } else {
        state
    }
}

// ---------------------------------------------------------------------------------------------
// Sweet berry bush
// ---------------------------------------------------------------------------------------------

/// `SweetBerryBushBlock.useWithoutItem(state, level, pos, player, hit)`: with berries (age > 1) the
/// client answers SUCCESS (the harvest is server-side); otherwise `super` (PASS).
fn sweet_berry_use_without_item(c: &mut Client, state: u16, _hit: &UseHit) -> IResult {
    let t = Table::get(c.v);
    if t.get_int(state, "age") > 1 {
        IResult::SUCCESS
    } else {
        IResult::Pass
    }
}

/// `SweetBerryBushBlock.useItemOn(stack, state, level, pos, player, hand, hit)`: bone meal on a
/// bush that is not fully grown passes; otherwise `super` (TRY_WITH_EMPTY_HAND).
fn sweet_berry_use_item_on(c: &mut Client, state: u16, stack: &ItemStack, _hand: Hand, _hit: &UseHit) -> IResult {
    let t = Table::get(c.v);
    let age = t.get_int(state, "age");
    let is_max_age = age == 3;
    if !is_max_age && items::item_is(c, stack, "minecraft:bone_meal") {
        IResult::Pass
    } else {
        IResult::TryEmptyHand
    }
}

// ---------------------------------------------------------------------------------------------
// Cocoa
// ---------------------------------------------------------------------------------------------

/// `CocoaBlock.getStateForPlacement(context)`: the first horizontal nearest-looking direction the
/// cocoa can survive on.
fn cocoa_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let mut state = t.default_state(block);
    let pos = ctx.clicked_pos();
    for d in ctx.nearest_looking_directions() {
        if d.axis().is_horizontal() {
            state = t.with_dir(state, "facing", d);
            if can_survive(lv, state, pos) {
                return Some(state);
            }
        }
    }
    None
}

/// `CocoaBlock.canSurvive(state, level, pos)`
fn cocoa_can_survive(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let relative = lv.get(pos.relative(lv.t.get_dir(state, "facing")));
    lv.in_tag(relative, "supports_cocoa")
}

/// `CocoaBlock.updateShape(...)`
fn cocoa_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    if direction == lv.t.get_dir(state, "facing") && !can_survive(lv, state, pos) {
        lv.t.air
    } else {
        state
    }
}

// ---------------------------------------------------------------------------------------------
// Chorus
// ---------------------------------------------------------------------------------------------

/// `ChorusFlowerBlock.canSurvive(state, level, pos)`: `this.plant` is the chorus plant.
fn chorus_flower_can_survive(lv: &Lv, _state: u16, pos: BlockPos) -> bool {
    let t = lv.t;
    let below = lv.get(pos.below());
    if !t.is_block(below, "minecraft:chorus_plant") && !lv.in_tag(below, "supports_chorus_flower") {
        if !t.flags(below).is_air() {
            return false;
        }
        let mut one_neighbour = false;
        for d in HORIZONTAL {
            let neighbour = lv.get(pos.relative(d));
            if t.is_block(neighbour, "minecraft:chorus_plant") {
                if one_neighbour {
                    return false;
                }
                one_neighbour = true;
            } else if !t.flags(neighbour).is_air() {
                return false;
            }
        }
        one_neighbour
    } else {
        true
    }
}

/// `ChorusFlowerBlock.updateShape(...)`: the scheduled tick is server-side; `super` keeps the state.
fn chorus_flower_update_shape(_lv: &Lv, state: u16, _pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    state
}

/// `ChorusPlantBlock.getStateWithConnections(level, pos, defaultState)` (public static).
pub fn chorus_state_with_connections(lv: &Lv, pos: BlockPos, default_state: u16) -> u16 {
    let t = lv.t;
    let block = t.block_of(default_state);
    let flower_or_block = |s: u16| t.block_of(s) == block || t.is_block(s, "minecraft:chorus_flower");
    let down = lv.get(pos.below());
    let up = lv.get(pos.above());
    let north = lv.get(pos.relative(Direction::North));
    let east = lv.get(pos.relative(Direction::East));
    let south = lv.get(pos.relative(Direction::South));
    let west = lv.get(pos.relative(Direction::West));
    let mut s = default_state;
    s = try_with_bool(t, s, "down", flower_or_block(down) || lv.in_tag(down, "supports_chorus_plant"));
    s = try_with_bool(t, s, "up", flower_or_block(up));
    s = try_with_bool(t, s, "north", flower_or_block(north));
    s = try_with_bool(t, s, "east", flower_or_block(east));
    s = try_with_bool(t, s, "south", flower_or_block(south));
    try_with_bool(t, s, "west", flower_or_block(west))
}

/// `ChorusPlantBlock.getStateForPlacement(context)`
fn chorus_plant_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    Some(chorus_state_with_connections(lv, ctx.clicked_pos(), lv.t.default_state(block)))
}

/// `ChorusPlantBlock.canSurvive(state, level, pos)`
fn chorus_plant_can_survive(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let t = lv.t;
    let below_state = lv.get(pos.below());
    let block_above_or_below = !t.flags(lv.get(pos.above())).is_air() && !t.flags(below_state).is_air();
    for d in HORIZONTAL {
        let neighbour_pos = pos.relative(d);
        let neighbour = lv.get(neighbour_pos);
        if t.same_block(neighbour, state) {
            if block_above_or_below {
                return false;
            }
            let below = lv.get(neighbour_pos.below());
            if t.same_block(below, state) || lv.in_tag(below, "supports_chorus_plant") {
                return true;
            }
        }
    }
    t.same_block(below_state, state) || lv.in_tag(below_state, "supports_chorus_plant")
}

/// `ChorusPlantBlock.updateShape(...)`: a missing support returns `super` (the state); otherwise
/// the face towards the neighbour is connected when it is chorus or a chorus-plant support.
fn chorus_plant_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, _neighbour_pos: BlockPos, neighbour_state: u16) -> u16 {
    let t = lv.t;
    if !can_survive(lv, state, pos) {
        return state;
    }
    let connect = t.same_block(neighbour_state, state)
        || t.is_block(neighbour_state, "minecraft:chorus_flower")
        || direction == Direction::Down && lv.in_tag(neighbour_state, "supports_chorus_plant");
    t.with_bool(state, dir_name(direction), connect)
}

// ---------------------------------------------------------------------------------------------
// Mangrove propagule and roots
// ---------------------------------------------------------------------------------------------

/// `MangrovePropaguleBlock.getStateForPlacement(context)`: `super` (the default state), waterlogged
/// from the clicked water, age 4.
fn mangrove_propagule_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let is_water_source = lv.fluid_is_water(ctx.clicked_pos());
    let state = t.with_bool(t.default_state(block), "waterlogged", is_water_source);
    Some(t.with_int(state, "age", 4))
}

/// `MangrovePropaguleBlock.canSurvive(state, level, pos)`: hanging propagules need the tag above,
/// the others `super` (VegetationBlock).
fn mangrove_propagule_can_survive(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    if lv.t.get_bool(state, "hanging") {
        lv.in_tag(lv.get(pos.above()), "supports_hanging_mangrove_propagule")
    } else {
        vegetation_can_survive(lv, state, pos)
    }
}

/// `MangrovePropaguleBlock.updateShape(...)`: the water tick is server-side; then `super`
/// (VegetationBlock), which turns the block to air when it cannot survive.
fn mangrove_propagule_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, neighbour_pos: BlockPos, neighbour_state: u16) -> u16 {
    if direction == Direction::Up && !can_survive(lv, state, pos) {
        lv.t.air
    } else {
        vegetation_update_shape(lv, state, pos, direction, neighbour_pos, neighbour_state)
    }
}

/// `MangroveRootsBlock.getStateForPlacement(context)`: `super` (default state) waterlogged from water.
fn mangrove_roots_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    Some(t.with_bool(t.default_state(block), "waterlogged", lv.fluid_is_water(ctx.clicked_pos())))
}

/// `MangroveRootsBlock.updateShape(...)`: the water tick is server-side; `super` keeps the state.
fn mangrove_roots_update_shape(_lv: &Lv, state: u16, _pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    state
}

// ---------------------------------------------------------------------------------------------
// SegmentableBlock (flower bed, leaf litter)
// ---------------------------------------------------------------------------------------------

/// `SegmentableBlock.getStateForPlacement(context, block, segment, FACING)`: add a segment to the
/// same block at the clicked position, or the default state facing away from the player.
fn segment_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx, segment: &str) -> Option<u16> {
    let t = lv.t;
    let state = lv.get(ctx.clicked_pos());
    if t.block_of(state) == block {
        let value = (t.get_int(state, segment) + 1).min(4);
        Some(t.with_int(state, segment, value))
    } else {
        Some(t.with_dir(t.default_state(block), "facing", ctx.horizontal_direction().opposite()))
    }
}

/// `SegmentableBlock.canBeReplaced(state, context, segment)`
fn segment_can_be_replaced(lv: &Lv, state: u16, ctx: &PlaceCtx, segment: &str) -> bool {
    let t = lv.t;
    !ctx.is_secondary_use_active() && item_is_block_item(t, &ctx.item, t.block_of(state)) && t.get_int(state, segment) < 4
}

/// `FlowerBedBlock.getStateForPlacement(context)`
fn flower_bed_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    segment_get_state_for_placement(lv, block, ctx, "flower_amount")
}

/// `FlowerBedBlock.canBeReplaced(state, context)`
fn flower_bed_can_be_replaced(lv: &Lv, state: u16, ctx: &PlaceCtx) -> bool {
    segment_can_be_replaced(lv, state, ctx, "flower_amount") || can_be_replaced_default(lv, state, ctx)
}

/// `LeafLitterBlock.getStateForPlacement(context)`
fn leaf_litter_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    segment_get_state_for_placement(lv, block, ctx, "segment_amount")
}

/// `LeafLitterBlock.canBeReplaced(state, context)`
fn leaf_litter_can_be_replaced(lv: &Lv, state: u16, ctx: &PlaceCtx) -> bool {
    segment_can_be_replaced(lv, state, ctx, "segment_amount") || can_be_replaced_default(lv, state, ctx)
}

/// `LeafLitterBlock.canSurvive(state, level, pos)`: the block below has a sturdy top face.
fn leaf_litter_can_survive(lv: &Lv, _state: u16, pos: BlockPos) -> bool {
    let below = pos.below();
    lv.face_sturdy(below, Direction::Up, SupportType::Full)
}

// ---------------------------------------------------------------------------------------------
// ShelfMushroomBlock (26.3, HorizontalDirectionalBlock, BonemealableBlock)
// ---------------------------------------------------------------------------------------------

/// `ShelfMushroomBlock.canSurvive(state, level, pos)`: the face opposite FACING must be sturdy.
fn shelf_mushroom_can_survive(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let facing = lv.t.get_dir(state, "facing");
    let support_pos = pos.relative(facing.opposite());
    lv.face_sturdy(support_pos, facing, SupportType::Full)
}

/// `ShelfMushroomBlock.getStateForPlacement(context)`: the first nearby horizontal direction whose
/// FACING = opposite survives; null (None) otherwise.
fn shelf_mushroom_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let mut state = lv.t.default_state(block);
    let pos = ctx.clicked_pos();
    for direction in ctx.nearest_looking_directions() {
        if direction.axis().is_horizontal() {
            state = lv.t.with_dir(state, "facing", direction.opposite());
            if can_survive(lv, state, pos) {
                return Some(state);
            }
        }
    }
    None
}

/// `ShelfMushroomBlock.updateShape(...)`: AIR when the facing support is gone; else unchanged.
fn shelf_mushroom_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    if direction == lv.t.get_dir(state, "facing").opposite() && !can_survive(lv, state, pos) {
        lv.t.air
    } else {
        state
    }
}

// ---------------------------------------------------------------------------------------------
// BonemealableBlock.isValidBonemealTarget (client side). `BonemealableBlock.isBonemealSuccess`
// and `performBonemeal` run on the server only. Golem's `BoneMealItem` reads the target through
// `blocks::is_valid_bonemeal_target`; the 26.3 `BonemealSource` argument is INTERACTION and no
// override reads it.
// ---------------------------------------------------------------------------------------------

/// `level.isInsideBuildHeight(pos)`: `minY <= pos.y <= maxY`.
pub(super) fn inside_build_height(lv: &Lv, pos: BlockPos) -> bool {
    pos.y >= lv.min_y() && pos.y <= lv.max_y()
}

/// `level.getBlockState(pos.above()).isAir() && level.isInsideBuildHeight(pos.above())`
pub(super) fn air_above_in_build_height(lv: &Lv, pos: BlockPos) -> bool {
    lv.t.is_air(lv.get(pos.above())) && inside_build_height(lv, pos.above())
}

/// `BonemealableBlock.hasSpreadableNeighbourPos(level, pos, blockToPlace)`: a horizontal
/// neighbour that `isEmptyBlock` and where `blockToPlace` (a state) can survive.
pub(super) fn has_spreadable_neighbour_pos(lv: &Lv, pos: BlockPos, block_to_place: u16) -> bool {
    HORIZONTAL.iter().any(|&d| {
        let neighbour = pos.relative(d);
        lv.t.is_air(lv.get(neighbour)) && can_survive(lv, block_to_place, neighbour)
    })
}

/// `CropBlock.getMaxAge()` of the crop `state`: 7; beetroot 3; torchflower crop 2.
fn crop_max_age(lv: &Lv, state: u16) -> i32 {
    if lv.t.instance_of(state, "BeetrootBlock") {
        3
    } else if lv.t.instance_of(state, "TorchflowerCropBlock") {
        2
    } else {
        7
    }
}

/// `CropBlock.isValidBonemealTarget(level, pos, state)`: `!this.isMaxAge(state)`.
fn crop_is_valid_bonemeal_target(lv: &Lv, state: u16, _pos: BlockPos) -> bool {
    lv.t.get_int(state, "age") < crop_max_age(lv, state)
}

/// `MushroomBlock.isValidBonemealTarget(level, pos, state)`: the huge-mushroom feature is looked up
/// in `ServerLevel` only, so the client answers false.
fn mushroom_is_valid_bonemeal_target(_lv: &Lv, _state: u16, _pos: BlockPos) -> bool {
    false
}

/// `AzaleaBlock.isValidBonemealTarget(level, pos, state)`: `level instanceof ServerLevel` is
/// needed for the tree height, so the client answers false.
fn azalea_is_valid_bonemeal_target(_lv: &Lv, _state: u16, _pos: BlockPos) -> bool {
    false
}

/// `SaplingBlock.isValidBonemealTarget(level, pos, state)`: `level instanceof ServerLevel` is
/// needed for the tree height, so the client answers false.
fn sapling_is_valid_bonemeal_target(_lv: &Lv, _state: u16, _pos: BlockPos) -> bool {
    false
}

/// `BonemealableFeaturePlacerBlock.isValidBonemealTarget(level, pos, state)`: `getBlockState(pos.above()).isAir()`.
fn feature_placer_is_valid_bonemeal_target(lv: &Lv, _state: u16, pos: BlockPos) -> bool {
    lv.t.is_air(lv.get(pos.above()))
}

/// `BushBlock.isValidBonemealTarget` (also `FireflyBushBlock`): `hasSpreadableNeighbourPos(level, pos, state)`.
fn bush_is_valid_bonemeal_target(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    has_spreadable_neighbour_pos(lv, pos, state)
}

/// `TallFlowerBlock.isValidBonemealTarget(level, pos, state)`: true.
fn tall_flower_is_valid_bonemeal_target(_lv: &Lv, _state: u16, _pos: BlockPos) -> bool {
    true
}

/// `FlowerBedBlock.isValidBonemealTarget(level, pos, state)`: true.
fn flower_bed_is_valid_bonemeal_target(_lv: &Lv, _state: u16, _pos: BlockPos) -> bool {
    true
}

/// `CocoaBlock.isValidBonemealTarget(level, pos, state)`: `state.getValue(AGE) < 2`.
fn cocoa_is_valid_bonemeal_target(lv: &Lv, state: u16, _pos: BlockPos) -> bool {
    lv.t.get_int(state, "age") < 2
}

/// `StemBlock.isValidBonemealTarget(level, pos, state)`: `state.getValue(AGE) != 7`.
fn stem_is_valid_bonemeal_target(lv: &Lv, state: u16, _pos: BlockPos) -> bool {
    lv.t.get_int(state, "age") != 7
}

/// `SweetBerryBushBlock.isValidBonemealTarget(level, pos, state)`: `age < 3`; 26.1.2 also needs
/// air above in build height.
fn sweet_berry_is_valid_bonemeal_target(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let not_fully_grown = lv.t.get_int(state, "age") < 3;
    if lv.v() == Version::V26_1 {
        not_fully_grown && air_above_in_build_height(lv, pos)
    } else {
        not_fully_grown
    }
}

/// `ShelfMushroomBlock.isValidBonemealTarget(level, pos, state, source)` (26.3): `state.getValue(AGE) < 1`.
fn shelf_mushroom_is_valid_bonemeal_target(lv: &Lv, state: u16, _pos: BlockPos) -> bool {
    lv.t.get_int(state, "age") < 1
}

/// `NetherFungusBlock.isValidBonemealTarget(level, pos, state)`: the block below is its
/// `requiredBlock` (crimson or warped nylium) and the block above is inside the build height.
fn nether_fungus_is_valid_bonemeal_target(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let required = match lv.t.d.state_block(state as u32).name {
        "minecraft:crimson_fungus" => "minecraft:crimson_nylium",
        "minecraft:warped_fungus" => "minecraft:warped_nylium",
        _ => return false,
    };
    lv.t.is_block(lv.get(pos.below()), required) && inside_build_height(lv, pos.above())
}

/// `MangrovePropaguleBlock.isValidBonemealTarget(level, pos, state)`: `!isHanging(state) || !isFullyGrown(state)`
/// (fully grown is age 4).
fn mangrove_propagule_is_valid_bonemeal_target(lv: &Lv, state: u16, _pos: BlockPos) -> bool {
    !lv.t.get_bool(state, "hanging") || lv.t.get_int(state, "age") != 4
}

/// `HangingMossBlock.getTip(level, pos)`: walk down while the block is this moss, then up one.
pub(super) fn hanging_moss_tip(lv: &Lv, pos: BlockPos, block: u32) -> BlockPos {
    let mut forward = pos;
    loop {
        forward = forward.below();
        if lv.t.block_of(lv.get(forward)) != block {
            break;
        }
    }
    forward.above()
}

/// `HangingMossBlock.isValidBonemealTarget(level, pos, state)`: the block below the tip can grow
/// (`canGrowInto`: air) and is inside the build height.
fn hanging_moss_is_valid_bonemeal_target(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let grow_pos = hanging_moss_tip(lv, pos, lv.t.block_of(state)).below();
    lv.t.is_air(lv.get(grow_pos)) && inside_build_height(lv, grow_pos)
}

/// `BambooStalkBlock.getHeightAboveUpToMax(level, pos)`
fn bamboo_height_above_up_to_max(lv: &Lv, pos: BlockPos) -> i32 {
    let mut height = 0;
    while height < 16 && lv.t.is_block(lv.get(pos.above_n(height + 1)), "minecraft:bamboo") {
        height += 1;
    }
    height
}

/// `BambooStalkBlock.getHeightBelowUpToMax(level, pos)`
fn bamboo_height_below_up_to_max(lv: &Lv, pos: BlockPos) -> i32 {
    let mut height = 0;
    while height < 16 && lv.t.is_block(lv.get(pos.offset(0, -(height + 1), 0)), "minecraft:bamboo") {
        height += 1;
    }
    height
}

/// `BambooStalkBlock.isValidBonemealTarget(level, pos, state)`: fewer than 16 blocks of bamboo in
/// the column, the top stalk is still growing (`STAGE` 0), and the growth position is empty and in
/// the build height.
fn bamboo_stalk_is_valid_bonemeal_target(lv: &Lv, _state: u16, pos: BlockPos) -> bool {
    let t = lv.t;
    let height_above = bamboo_height_above_up_to_max(lv, pos);
    let height_below = bamboo_height_below_up_to_max(lv, pos);
    let growth_pos = pos.above_n(height_above + 1);
    height_above + height_below + 1 < 16
        && t.get_int(lv.get(pos.above_n(height_above)), "stage") != 1
        && inside_build_height(lv, growth_pos)
        && t.is_air(lv.get(growth_pos))
}

/// `BambooSaplingBlock.isValidBonemealTarget(level, pos, state)`: `air above && isInsideBuildHeight(above)`.
fn bamboo_sapling_is_valid_bonemeal_target(lv: &Lv, _state: u16, pos: BlockPos) -> bool {
    air_above_in_build_height(lv, pos)
}
