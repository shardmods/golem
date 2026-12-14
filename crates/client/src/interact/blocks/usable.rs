//! Batch "usable" (ported from ref/src/26.2/net/minecraft/world/level/block): CakeBlock CandleBlock CandleCakeBlock CampfireBlock AbstractCauldronBlock ComposterBlock FlowerPotBlock RespawnAnchorBlock BeehiveBlock ChiseledBookShelfBlock DecoratedPotBlock ShelfBlock PumpkinBlock CopperGolemStatueBlock WeatheringCopperGolemStatueBlock VaultBlock.
//!
//! Client side only: every `if (!level.isClientSide())` branch is skipped, so the blocks change
//! only where Java changes them on the client (`level.setBlock` outside those branches).

use super::{can_be_replaced_default, can_survive, item_is_block_item, BlockClass, Lv, UseHit};
use crate::client::Client;
use crate::interact::hand::Hand;
use crate::interact::items;
use crate::interact::level;
use crate::interact::place::PlaceCtx;
use crate::interact::result::IResult;
use crate::interact::world::Table;
use crate::interact::swing;
use golem::data::GameData;
use golem_item::{Kind, Value};
use golem_math::shapes::{join_is_not_empty, BooleanOp};
use golem_math::{BlockPos, Direction, VoxelShape};
use golem_proto::item::ItemStack;
use golem_proto::Version;

pub(super) const CLASSES: &[BlockClass] = &[
    BlockClass {
        name: "CakeBlock",
        can_survive: Some(cake_can_survive),
        update_shape: Some(cake_update_shape),
        use_without_item: Some(cake_use_without_item),
        use_item_on: Some(cake_use_item_on),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "CandleBlock",
        get_state_for_placement: Some(candle_get_state_for_placement),
        can_be_replaced: Some(candle_can_be_replaced),
        can_survive: Some(candle_can_survive),
        update_shape: Some(candle_update_shape),
        use_item_on: Some(candle_use_item_on),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "CandleCakeBlock",
        can_survive: Some(candle_cake_can_survive),
        update_shape: Some(candle_cake_update_shape),
        use_without_item: Some(candle_cake_use_without_item),
        use_item_on: Some(candle_cake_use_item_on),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "CampfireBlock",
        get_state_for_placement: Some(campfire_get_state_for_placement),
        update_shape: Some(campfire_update_shape),
        use_item_on: Some(campfire_use_item_on),
        ..BlockClass::EMPTY
    },
    BlockClass { name: "AbstractCauldronBlock", use_item_on: Some(cauldron_use_item_on), ..BlockClass::EMPTY },
    BlockClass {
        name: "ComposterBlock",
        use_without_item: Some(composter_use_without_item),
        use_item_on: Some(composter_use_item_on),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "FlowerPotBlock",
        update_shape: Some(flower_pot_update_shape),
        use_without_item: Some(flower_pot_use_without_item),
        use_item_on: Some(flower_pot_use_item_on),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "RespawnAnchorBlock",
        use_without_item: Some(respawn_use_without_item),
        use_item_on: Some(respawn_use_item_on),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "BeehiveBlock",
        get_state_for_placement: Some(beehive_get_state_for_placement),
        update_shape: Some(beehive_update_shape),
        use_item_on: Some(beehive_use_item_on),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "ChiseledBookShelfBlock",
        get_state_for_placement: Some(bookshelf_get_state_for_placement),
        use_without_item: Some(bookshelf_use_without_item),
        use_item_on: Some(bookshelf_use_item_on),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "DecoratedPotBlock",
        get_state_for_placement: Some(decorated_pot_get_state_for_placement),
        update_shape: Some(decorated_pot_update_shape),
        use_without_item: Some(decorated_pot_use_without_item),
        use_item_on: Some(decorated_pot_use_item_on),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "ShelfBlock",
        get_state_for_placement: Some(shelf_get_state_for_placement),
        update_shape: Some(shelf_update_shape),
        use_item_on: Some(shelf_use_item_on),
        ..BlockClass::EMPTY
    },
    BlockClass { name: "PumpkinBlock", use_item_on: Some(pumpkin_use_item_on), ..BlockClass::EMPTY },
    BlockClass {
        name: "CopperGolemStatueBlock",
        get_state_for_placement: Some(statue_get_state_for_placement),
        update_shape: Some(statue_update_shape),
        use_item_on: Some(statue_use_item_on),
        ..BlockClass::EMPTY
    },
    BlockClass { name: "WeatheringCopperGolemStatueBlock", use_item_on: Some(weathering_statue_use_item_on), ..BlockClass::EMPTY },
    BlockClass {
        name: "VaultBlock",
        get_state_for_placement: Some(vault_get_state_for_placement),
        use_item_on: Some(vault_use_item_on),
        ..BlockClass::EMPTY
    },
];

// ---------------------------------------------------------------------------------------------
// Shared helpers (ports of Java methods these classes call on other classes)
// ---------------------------------------------------------------------------------------------

/// `Block.byItem(item)`: the block of a block item; None for AIR and for items without a block.
fn block_by_item(t: &Table, stack: &ItemStack) -> Option<u32> {
    if stack.is_empty() {
        None
    } else {
        t.d.item(stack.item as u32).block
    }
}

/// `block instanceof X` for a block id (`X` a Java simple class name).
fn block_is_class(t: &Table, block: u32, class: &str) -> bool {
    t.d.class_is(t.d.block(block).class, class)
}

/// `new ItemStack(Items.X)` by registry name (count 1).
fn item_stack_of(d: &GameData, item_name: &str) -> ItemStack {
    ItemStack::new(d.item_id(item_name).unwrap_or(0) as i32, 1)
}

/// `CandleBlock.extinguish` / `AbstractCandleBlock.setLit`: `level.setBlock(pos, state.setValue(LIT, false), 11)`
/// (the particles and sound are client effects without packets).
fn extinguish_candle(c: &mut Client, state: u16, pos: BlockPos) {
    let t = Table::get(c.v);
    level::set_block(c, pos, t.with_bool(state, "lit", false), 11);
}

/// `Level.removeBlock(pos, false)`: `setBlock(pos, fluidState.createLegacyBlock(), 3)`. A waterlogged
/// block leaves a water source behind, anything else air.
fn remove_block(c: &mut Client, pos: BlockPos, state: u16) {
    let t = Table::get(c.v);
    let legacy = if t.has_prop(state, "waterlogged") && t.get_bool(state, "waterlogged") { t.default_of("minecraft:water") } else { t.air };
    level::set_block(c, pos, legacy, 3);
}

/// `player.canEat(false)`: `invulnerable || foodData.needsFood()` (`foodLevel < 20`).
fn can_eat(c: &Client) -> bool {
    let Some(pl) = c.play.as_ref() else { return false };
    pl.player.abilities().invulnerable || pl.player.food_level < 20
}

/// `player.getFoodData().eat(nutrition, saturation)` on the client. Golem keeps only the food
/// level; the saturation is not modelled.
fn food_eat(c: &mut Client, nutrition: i32) {
    if let Some(pl) = c.play.as_mut() {
        pl.player.food_level = (nutrition + pl.player.food_level).clamp(0, 20);
    }
}

/// `player.getInventory().add(itemStack)` (golem-menu's `Inventory.add`). Returns whether the
/// stack was (partly) added.
fn inventory_add(c: &mut Client, mut stack: ItemStack) -> bool {
    crate::interact::hand::inventory_add(c, &mut stack)
}

/// `SelectableSlotContainer.getHitSlot(hitResult, blockFacing)` for a `rows` x `columns` shelf:
/// the slot (`column + row * columns`) under the hit point, None when the hit is not on `block_facing`.
fn hit_slot(hit: &UseHit, block_facing: Direction, rows: i32, columns: i32) -> Option<i32> {
    let hit_dir = hit.direction;
    if block_facing != hit_dir {
        return None;
    }
    let hit_block_pos = hit.pos.relative(hit_dir);
    let rel_x = hit.location.x - hit_block_pos.x as f64;
    let rel_y = hit.location.y - hit_block_pos.y as f64;
    let rel_z = hit.location.z - hit_block_pos.z as f64;
    let (x, y) = match hit_dir {
        Direction::North => ((1.0 - rel_x) as f32, rel_y as f32),
        Direction::South => (rel_x as f32, rel_y as f32),
        Direction::West => (rel_z as f32, rel_y as f32),
        Direction::East => ((1.0 - rel_z) as f32, rel_y as f32),
        Direction::Down | Direction::Up => return None,
    };
    let row = section(1.0f32 - y, rows);
    let column = section(x, columns);
    Some(column + row * columns)
}

/// `SelectableSlotContainer.getSection(relativeCoordinate, maxSections)`
fn section(relative: f32, max_sections: i32) -> i32 {
    let targeted_pixel = relative * 16.0;
    let section_size = 16.0 / max_sections as f32;
    ((targeted_pixel / section_size).floor() as i32).clamp(0, max_sections - 1)
}

/// `CampfireBlock.isSmokeSource(state)`: `state.is(Blocks.HAY_BLOCK)`
fn is_smoke_source(t: &Table, state: u16) -> bool {
    t.is_block(state, "minecraft:hay_block")
}

/// `CampfireBlock.isLitCampfire(state)`
fn is_lit_campfire(lv: &Lv, state: u16) -> bool {
    lv.t.has_prop(state, "lit") && lv.in_tag(state, "campfires") && lv.t.get_bool(state, "lit")
}

/// `CampfireBlock.isSmokeyPos(level, pos)`
fn is_smokey_pos(lv: &Lv, pos: BlockPos) -> bool {
    // SHAPE_VIRTUAL_POST = Block.column(4.0, 0.0, 16.0)
    let virtual_post = VoxelShape::create(0.375, 0.0, 0.375, 0.625, 1.0, 0.625);
    for i in 1..=5 {
        let pos_to_check = pos.offset(0, -i, 0);
        let block_state = lv.get(pos_to_check);
        if is_lit_campfire(lv, block_state) {
            return true;
        }
        let smoke_blocked = join_is_not_empty(virtual_post.view(), lv.t.collision(block_state).view(), BooleanOp::And);
        if smoke_blocked {
            let below_state = lv.get(pos_to_check.below());
            return is_lit_campfire(lv, below_state);
        }
    }
    false
}

// ---------------------------------------------------------------------------------------------
// CakeBlock (Block)
// ---------------------------------------------------------------------------------------------

/// `CakeBlock.canSurvive(state, level, pos)`: `level.getBlockState(pos.below()).isSolid()`
fn cake_can_survive(lv: &Lv, _state: u16, pos: BlockPos) -> bool {
    lv.t.flags(lv.get(pos.below())).is_solid()
}

/// `CakeBlock.updateShape(...)`: an unsupported cake turns into air; otherwise `super` (no change).
fn cake_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    if direction == Direction::Down && !can_survive(lv, state, pos) {
        lv.t.air
    } else {
        state
    }
}

/// `CakeBlock.useWithoutItem(state, level, pos, player, hitResult)` (client branch)
fn cake_use_without_item(c: &mut Client, state: u16, hit: &UseHit) -> IResult {
    // if (level.isClientSide()) { if (eat(...).consumesAction()) return SUCCESS; if (main hand empty) return CONSUME; }
    if cake_eat(c, hit.pos, state).consumes_action() {
        return IResult::SUCCESS;
    }
    if crate::interact::hand::main_hand(c).is_empty() {
        return IResult::CONSUME;
    }
    cake_eat(c, hit.pos, state)
}

/// `CakeBlock.eat(level, pos, state, player)`
fn cake_eat(c: &mut Client, pos: BlockPos, state: u16) -> IResult {
    let t = Table::get(c.v);
    if !can_eat(c) {
        return IResult::Pass;
    }
    // player.awardStat(EAT_CAKE_SLICE): a client statistic, nothing sent
    food_eat(c, 2);
    let bites = t.get_int(state, "bites");
    if bites < 6 {
        level::set_block(c, pos, t.with_int(state, "bites", bites + 1), 3);
    } else {
        remove_block(c, pos, state);
    }
    IResult::SUCCESS
}

/// `CakeBlock.useItemOn(itemStack, state, level, pos, player, hand, hitResult)`
fn cake_use_item_on(c: &mut Client, state: u16, stack: &ItemStack, hand: Hand, hit: &UseHit) -> IResult {
    let t = Table::get(c.v);
    // if (itemStack.is(CANDLES) && bites == 0 && Block.byItem(item) instanceof CandleBlock candleBlock)
    if items::item_in_tag(c, stack, "candles") && t.get_int(state, "bites") == 0 {
        if let Some(candle) = block_by_item(t, stack) {
            if block_is_class(t, candle, "CandleBlock") {
                items::consume(c, hand, 1);
                // level.setBlockAndUpdate(pos, CandleCakeBlock.byCandle(candleBlock))
                let cake = t.default_of(&format!("{}_cake", t.d.block(candle).name));
                level::set_block(c, hit.pos, cake, 3);
                return IResult::SUCCESS;
            }
        }
    }
    IResult::TryEmptyHand
}

// ---------------------------------------------------------------------------------------------
// CandleBlock (AbstractCandleBlock)
// ---------------------------------------------------------------------------------------------

/// `CandleBlock.getStateForPlacement(context)`
fn candle_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let pos = ctx.clicked_pos();
    let state = lv.get(pos);
    if t.block_of(state) == block {
        return Some(t.cycle(state, "candles"));
    }
    let is_water_source = lv.fluid_is_water(pos);
    Some(t.with_bool(t.default_state(block), "waterlogged", is_water_source))
}

/// `CandleBlock.canBeReplaced(state, context)`
fn candle_can_be_replaced(lv: &Lv, state: u16, ctx: &PlaceCtx) -> bool {
    let t = lv.t;
    if !ctx.is_secondary_use_active() && item_is_block_item(t, &ctx.item, t.block_of(state)) && t.get_int(state, "candles") < 4 {
        true
    } else {
        can_be_replaced_default(lv, state, ctx)
    }
}

/// `CandleBlock.canSurvive(state, level, pos)`: `Block.canSupportCenter(level, pos.below(), UP)`
fn candle_can_survive(lv: &Lv, _state: u16, pos: BlockPos) -> bool {
    lv.can_support_center(pos.below(), Direction::Up)
}

/// `CandleBlock.updateShape(...)`: the water tick is server-only; `super` leaves the state unchanged.
fn candle_update_shape(_lv: &Lv, state: u16, _pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    state
}

/// `CandleBlock.useItemOn(itemStack, state, level, pos, player, hand, hitResult)`
fn candle_use_item_on(c: &mut Client, state: u16, stack: &ItemStack, _hand: Hand, hit: &UseHit) -> IResult {
    let t = Table::get(c.v);
    let Some(may_build) = Lv::new(c).map(|lv| lv.may_build()) else { return IResult::TryEmptyHand };
    if stack.is_empty() && may_build && t.get_bool(state, "lit") {
        extinguish_candle(c, state, hit.pos);
        return IResult::SUCCESS;
    }
    // super.useItemOn: AbstractCandleBlock does not override it, so Block's TRY_WITH_EMPTY_HAND
    IResult::TryEmptyHand
}

// ---------------------------------------------------------------------------------------------
// CandleCakeBlock (AbstractCandleBlock)
// ---------------------------------------------------------------------------------------------

/// `CandleCakeBlock.canSurvive(state, level, pos)`: `level.getBlockState(pos.below()).isSolid()`
fn candle_cake_can_survive(lv: &Lv, _state: u16, pos: BlockPos) -> bool {
    lv.t.flags(lv.get(pos.below())).is_solid()
}

/// `CandleCakeBlock.updateShape(...)`
fn candle_cake_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    if direction == Direction::Down && !can_survive(lv, state, pos) {
        lv.t.air
    } else {
        state
    }
}

/// `CandleCakeBlock.candleHit(hitResult)`: the hit point is in the candle (above y + 0.5).
fn candle_hit(hit: &UseHit) -> bool {
    hit.location.y - hit.pos.y as f64 > 0.5
}

/// `CandleCakeBlock.useItemOn(itemStack, state, level, pos, player, hand, hitResult)`
fn candle_cake_use_item_on(c: &mut Client, state: u16, stack: &ItemStack, _hand: Hand, hit: &UseHit) -> IResult {
    let t = Table::get(c.v);
    if items::item_is(c, stack, "minecraft:flint_and_steel") || items::item_is(c, stack, "minecraft:fire_charge") {
        return IResult::Pass;
    }
    if candle_hit(hit) && stack.is_empty() && t.get_bool(state, "lit") {
        extinguish_candle(c, state, hit.pos);
        return IResult::SUCCESS;
    }
    IResult::TryEmptyHand
}

/// `CandleCakeBlock.useWithoutItem(state, level, pos, player, hitResult)`: eats the cake slice.
fn candle_cake_use_without_item(c: &mut Client, _state: u16, hit: &UseHit) -> IResult {
    let t = Table::get(c.v);
    // CakeBlock.eat(level, pos, Blocks.CAKE.defaultBlockState(), player); dropResources is server-only
    let cake = t.default_of("minecraft:cake");
    cake_eat(c, hit.pos, cake)
}

// ---------------------------------------------------------------------------------------------
// CampfireBlock (BaseEntityBlock)
// ---------------------------------------------------------------------------------------------

/// `CampfireBlock.getStateForPlacement(context)`
fn campfire_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let pos = ctx.clicked_pos();
    let replaced_water = lv.fluid_is_water(pos);
    let mut s = t.default_state(block);
    s = t.with_bool(s, "waterlogged", replaced_water);
    s = t.with_bool(s, "signal_fire", is_smoke_source(t, lv.get(pos.below())));
    s = t.with_bool(s, "lit", !replaced_water);
    s = t.with_dir(s, "facing", ctx.horizontal_direction());
    Some(s)
}

/// `CampfireBlock.updateShape(...)`: a neighbour below sets the signal fire flag; the water tick is server-only.
fn campfire_update_shape(lv: &Lv, state: u16, _pos: BlockPos, direction: Direction, _neighbour_pos: BlockPos, neighbour_state: u16) -> u16 {
    if direction == Direction::Down {
        lv.t.with_bool(state, "signal_fire", is_smoke_source(lv.t, neighbour_state))
    } else {
        state
    }
}


/// `CampfireBlock.useItemOn(itemStack, state, level, pos, player, hand, hitResult)`
fn campfire_use_item_on(c: &mut Client, state: u16, stack: &ItemStack, _hand: Hand, hit: &UseHit) -> IResult {
    // level.getBlockEntity(pos) instanceof CampfireBlockEntity campfire (placeFood is server-only):
    // level.recipeAccess().propertySet(RecipePropertySet.CAMPFIRE_INPUT).test(itemInHand): the
    // property set the server synchronised (ClientboundUpdateRecipesPacket; inventory's Env)
    if c.interact.block_entities.get(hit.pos).is_some() && c.inventory.env().is_some_and(|e| e.prop("minecraft:campfire_input", stack)) {
        return IResult::CONSUME;
    }
    // 26.3: `itemStack.is(ItemTags.DOUSES_CAMPFIRES) && state.getValue(LIT)` puts out a lit campfire.
    // The levelEvent 1009 and douse() are client-skipped for particles only; hurtAndBreak is server-only.
    if c.v >= Version::V26_3 && items::item_in_tag(c, stack, "douses_campfires") && Table::get(c.v).get_bool(state, "lit") {
        // level.setBlockAndUpdate(pos, state.setValue(LIT, false))
        let unlit = Table::get(c.v).with_bool(state, "lit", false);
        level::set_block(c, hit.pos, unlit, 3);
        return IResult::SUCCESS;
    }
    IResult::TryEmptyHand
}

// ---------------------------------------------------------------------------------------------
// AbstractCauldronBlock (Block, abstract) and its CauldronInteraction.Dispatcher
// ---------------------------------------------------------------------------------------------

/// The `CauldronInteraction.Dispatcher` a cauldron block was built with: CauldronBlock = EMPTY,
/// LavaCauldronBlock = LAVA, LayeredCauldronBlock = WATER or POWDER_SNOW (by block).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Dispatcher {
    Empty,
    Water,
    Lava,
    PowderSnow,
}

fn cauldron_dispatcher(block_name: &str) -> Dispatcher {
    match block_name {
        "minecraft:water_cauldron" => Dispatcher::Water,
        "minecraft:lava_cauldron" => Dispatcher::Lava,
        "minecraft:powder_snow_cauldron" => Dispatcher::PowderSnow,
        _ => Dispatcher::Empty,
    }
}

/// `DyeColor` names, in `DyeColor` order (the `Items.BANNER` and `Items.DYED_SHULKER_BOX` lists).
const DYE_COLORS: [&str; 16] = [
    "white", "orange", "magenta", "light_blue", "yellow", "lime", "pink", "gray", "light_gray", "cyan", "purple", "blue", "brown", "green", "red", "black",
];

/// `PotionContents.is(Potions.WATER)` of the stack's `potion_contents` component.
fn potion_is_water(c: &Client, stack: &ItemStack) -> bool {
    let v = c.v;
    let Some(water) = golem::data::get(v).registry_id("potion", "water") else { return false };
    matches!(stack.get(Kind::PotionContents, v), Some(Value::PotionContents(p)) if p.potion == Some(water as i32))
}

/// `AbstractCauldronBlock.useItemOn(...)`: `interactions.get(itemStack).interact(...)`. Every
/// `CauldronInteractions` behaviour changes the cauldron or the hands only inside `!isClientSide()`,
/// so the client result is the interaction's return value.
fn cauldron_use_item_on(c: &mut Client, state: u16, stack: &ItemStack, _hand: Hand, hit: &UseHit) -> IResult {
    let t = Table::get(c.v);
    let dispatcher = cauldron_dispatcher(t.d.block(t.block_of(state)).name);
    let under_water = match Lv::new(c) {
        Some(lv) => lv.is_water_at(hit.pos.above()),
        None => return IResult::Pass,
    };
    cauldron_client_result(c, dispatcher, state, stack, under_water)
}

/// `CauldronInteraction.interact(...)` of `Dispatcher.get(itemStack)`, client side.
fn cauldron_client_result(c: &Client, dispatcher: Dispatcher, state: u16, stack: &ItemStack, under_water: bool) -> IResult {
    if stack.is_empty() {
        return IResult::TryEmptyHand;
    }
    let t = Table::get(c.v);
    // Dispatcher.get: the tag entries first (WATER: CAULDRON_CAN_REMOVE_DYE -> dyedItemIteration)
    if dispatcher == Dispatcher::Water && items::item_in_tag(c, stack, "cauldron_can_remove_dye") {
        return if stack.has(Kind::DyedColor, c.v) { IResult::SUCCESS } else { IResult::TryEmptyHand };
    }
    // addDefaultInteractions: every dispatcher has the three buckets below
    if items::item_is(c, stack, "minecraft:lava_bucket") {
        return if under_water { IResult::CONSUME } else { IResult::SUCCESS }; // fillLavaInteraction
    }
    if items::item_is(c, stack, "minecraft:water_bucket") {
        return IResult::SUCCESS; // fillWaterInteraction -> emptyBucket
    }
    if items::item_is(c, stack, "minecraft:powder_snow_bucket") {
        return if under_water { IResult::CONSUME } else { IResult::SUCCESS }; // fillPowderSnowInteraction
    }
    let level_is_3 = t.get_int(state, "level") == 3;
    match dispatcher {
        Dispatcher::Empty => {
            if items::item_is(c, stack, "minecraft:potion") && potion_is_water(c, stack) {
                IResult::SUCCESS
            } else {
                IResult::TryEmptyHand
            }
        }
        Dispatcher::Water => {
            if items::item_is(c, stack, "minecraft:bucket") {
                // fillBucket(... LEVEL == 3 ...)
                return if level_is_3 { IResult::SUCCESS } else { IResult::TryEmptyHand };
            }
            if items::item_is(c, stack, "minecraft:glass_bottle") {
                return IResult::SUCCESS;
            }
            if items::item_is(c, stack, "minecraft:potion") {
                return if !level_is_3 && potion_is_water(c, stack) { IResult::SUCCESS } else { IResult::TryEmptyHand };
            }
            if DYE_COLORS.iter().any(|col| items::item_is(c, stack, &format!("minecraft:{col}_banner"))) {
                // bannerInteraction: needs banner patterns to remove
                let has_patterns = matches!(stack.get(Kind::BannerPatterns, c.v), Some(Value::BannerPatterns(l)) if !l.is_empty());
                return if has_patterns { IResult::SUCCESS } else { IResult::TryEmptyHand };
            }
            if DYE_COLORS.iter().any(|col| items::item_is(c, stack, &format!("minecraft:{col}_shulker_box"))) {
                // shulkerBoxInteraction: Block.byItem(item) instanceof ShulkerBoxBlock
                let is_box = block_by_item(t, stack).is_some_and(|b| block_is_class(t, b, "ShulkerBoxBlock"));
                return if is_box { IResult::SUCCESS } else { IResult::TryEmptyHand };
            }
            IResult::TryEmptyHand
        }
        Dispatcher::Lava => {
            if items::item_is(c, stack, "minecraft:bucket") {
                IResult::SUCCESS // fillBucket(canFill = always)
            } else {
                IResult::TryEmptyHand
            }
        }
        Dispatcher::PowderSnow => {
            if items::item_is(c, stack, "minecraft:bucket") {
                if level_is_3 {
                    IResult::SUCCESS
                } else {
                    IResult::TryEmptyHand
                }
            } else {
                IResult::TryEmptyHand
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// ComposterBlock (Block)
// ---------------------------------------------------------------------------------------------

/// `ComposterBlock.COMPOSTABLES` keys (`bootStrap`), by item.
const COMPOSTABLES: &[&str] = &[
    "minecraft:jungle_leaves",
    "minecraft:oak_leaves",
    "minecraft:spruce_leaves",
    "minecraft:dark_oak_leaves",
    "minecraft:pale_oak_leaves",
    "minecraft:acacia_leaves",
    "minecraft:cherry_leaves",
    "minecraft:birch_leaves",
    "minecraft:azalea_leaves",
    "minecraft:mangrove_leaves",
    "minecraft:oak_sapling",
    "minecraft:spruce_sapling",
    "minecraft:birch_sapling",
    "minecraft:jungle_sapling",
    "minecraft:acacia_sapling",
    "minecraft:cherry_sapling",
    "minecraft:dark_oak_sapling",
    "minecraft:pale_oak_sapling",
    "minecraft:mangrove_propagule",
    "minecraft:beetroot_seeds",
    "minecraft:dried_kelp",
    "minecraft:short_grass",
    "minecraft:kelp",
    "minecraft:melon_seeds",
    "minecraft:pumpkin_seeds",
    "minecraft:seagrass",
    "minecraft:sweet_berries",
    "minecraft:glow_berries",
    "minecraft:wheat_seeds",
    "minecraft:moss_carpet",
    "minecraft:pale_moss_carpet",
    "minecraft:pale_hanging_moss",
    "minecraft:pink_petals",
    "minecraft:wildflowers",
    "minecraft:leaf_litter",
    "minecraft:small_dripleaf",
    "minecraft:hanging_roots",
    "minecraft:mangrove_roots",
    "minecraft:torchflower_seeds",
    "minecraft:pitcher_pod",
    "minecraft:firefly_bush",
    "minecraft:bush",
    "minecraft:cactus_flower",
    "minecraft:dry_short_grass",
    "minecraft:dry_tall_grass",
    "minecraft:dried_kelp_block",
    "minecraft:tall_grass",
    "minecraft:flowering_azalea_leaves",
    "minecraft:cactus",
    "minecraft:sugar_cane",
    "minecraft:vine",
    "minecraft:nether_sprouts",
    "minecraft:weeping_vines",
    "minecraft:twisting_vines",
    "minecraft:melon_slice",
    "minecraft:glow_lichen",
    "minecraft:sea_pickle",
    "minecraft:lily_pad",
    "minecraft:pumpkin",
    "minecraft:carved_pumpkin",
    "minecraft:melon",
    "minecraft:apple",
    "minecraft:beetroot",
    "minecraft:carrot",
    "minecraft:cocoa_beans",
    "minecraft:potato",
    "minecraft:wheat",
    "minecraft:brown_mushroom",
    "minecraft:red_mushroom",
    "minecraft:mushroom_stem",
    "minecraft:crimson_fungus",
    "minecraft:warped_fungus",
    "minecraft:nether_wart",
    "minecraft:crimson_roots",
    "minecraft:warped_roots",
    "minecraft:shroomlight",
    "minecraft:dandelion",
    "minecraft:poppy",
    "minecraft:blue_orchid",
    "minecraft:allium",
    "minecraft:azure_bluet",
    "minecraft:red_tulip",
    "minecraft:orange_tulip",
    "minecraft:white_tulip",
    "minecraft:pink_tulip",
    "minecraft:oxeye_daisy",
    "minecraft:cornflower",
    "minecraft:lily_of_the_valley",
    "minecraft:wither_rose",
    "minecraft:open_eyeblossom",
    "minecraft:closed_eyeblossom",
    "minecraft:fern",
    "minecraft:sunflower",
    "minecraft:lilac",
    "minecraft:rose_bush",
    "minecraft:peony",
    "minecraft:large_fern",
    "minecraft:spore_blossom",
    "minecraft:azalea",
    "minecraft:moss_block",
    "minecraft:pale_moss_block",
    "minecraft:big_dripleaf",
    "minecraft:hay_block",
    "minecraft:brown_mushroom_block",
    "minecraft:red_mushroom_block",
    "minecraft:nether_wart_block",
    "minecraft:warped_wart_block",
    "minecraft:flowering_azalea",
    "minecraft:bread",
    "minecraft:baked_potato",
    "minecraft:cookie",
    "minecraft:torchflower",
    "minecraft:pitcher_plant",
    "minecraft:cake",
    "minecraft:pumpkin_pie",
];

/// `ComposterBlock.useWithoutItem(...)`: a full composter gives its bone meal (the item entity is
/// server-side) and empties (`empty(...)`, client `setBlock`).
fn composter_use_without_item(c: &mut Client, state: u16, hit: &UseHit) -> IResult {
    let t = Table::get(c.v);
    if t.get_int(state, "level") == 8 {
        // extractProduce: the bone meal entity is spawned on the server only; empty() sets LEVEL 0
        level::set_block(c, hit.pos, t.with_int(state, "level", 0), 3);
        IResult::SUCCESS
    } else {
        IResult::Pass
    }
}

/// `ComposterBlock.useItemOn(itemStack, state, level, pos, player, hand, hitResult)`
fn composter_use_item_on(c: &mut Client, state: u16, stack: &ItemStack, _hand: Hand, _hit: &UseHit) -> IResult {
    let t = Table::get(c.v);
    let fill_level = t.get_int(state, "level");
    // 26.3: `itemStack.get(DataComponents.COMPOSTABLE) != null`; before 26.3: `COMPOSTABLES.containsKey(item)`
    let compostable = if c.v >= Version::V26_3 {
        !stack.is_empty() && stack.has(Kind::Compostable, c.v)
    } else {
        COMPOSTABLES.iter().any(|name| items::item_is(c, stack, name))
    };
    if fill_level < 8 && compostable {
        // addItem / levelEvent / consume are inside `fillLevel < 7 && !isClientSide()`
        return IResult::SUCCESS;
    }
    IResult::TryEmptyHand
}

// ---------------------------------------------------------------------------------------------
// FlowerPotBlock (Block)
// ---------------------------------------------------------------------------------------------

/// `Blocks.POTTED_*` and the plant each `FlowerPotBlock` was built with: (pot, plant).
/// 26.3 `FlowerPotBlock` bootstrap entries added to `POTTED` (`Blocks.POTTED_POPLAR_SAPLING`).
const POTTED_26_3_ADDED: &[(&str, &str)] = &[("minecraft:potted_poplar_sapling", "minecraft:poplar_sapling")];

/// The `POTTED` pairs of version `v`.
fn potted_pairs(v: Version) -> impl Iterator<Item = &'static (&'static str, &'static str)> {
    let extra: &'static [(&str, &str)] = if v >= Version::V26_3 { POTTED_26_3_ADDED } else { &[] };
    POTTED.iter().chain(extra.iter())
}

const POTTED: &[(&str, &str)] = &[

    ("minecraft:potted_torchflower", "minecraft:torchflower"),
    ("minecraft:potted_oak_sapling", "minecraft:oak_sapling"),
    ("minecraft:potted_spruce_sapling", "minecraft:spruce_sapling"),
    ("minecraft:potted_birch_sapling", "minecraft:birch_sapling"),
    ("minecraft:potted_jungle_sapling", "minecraft:jungle_sapling"),
    ("minecraft:potted_acacia_sapling", "minecraft:acacia_sapling"),
    ("minecraft:potted_cherry_sapling", "minecraft:cherry_sapling"),
    ("minecraft:potted_dark_oak_sapling", "minecraft:dark_oak_sapling"),
    ("minecraft:potted_pale_oak_sapling", "minecraft:pale_oak_sapling"),
    ("minecraft:potted_mangrove_propagule", "minecraft:mangrove_propagule"),
    ("minecraft:potted_fern", "minecraft:fern"),
    ("minecraft:potted_dandelion", "minecraft:dandelion"),
    ("minecraft:potted_golden_dandelion", "minecraft:golden_dandelion"),
    ("minecraft:potted_poppy", "minecraft:poppy"),
    ("minecraft:potted_blue_orchid", "minecraft:blue_orchid"),
    ("minecraft:potted_allium", "minecraft:allium"),
    ("minecraft:potted_azure_bluet", "minecraft:azure_bluet"),
    ("minecraft:potted_red_tulip", "minecraft:red_tulip"),
    ("minecraft:potted_orange_tulip", "minecraft:orange_tulip"),
    ("minecraft:potted_white_tulip", "minecraft:white_tulip"),
    ("minecraft:potted_pink_tulip", "minecraft:pink_tulip"),
    ("minecraft:potted_oxeye_daisy", "minecraft:oxeye_daisy"),
    ("minecraft:potted_cornflower", "minecraft:cornflower"),
    ("minecraft:potted_lily_of_the_valley", "minecraft:lily_of_the_valley"),
    ("minecraft:potted_wither_rose", "minecraft:wither_rose"),
    ("minecraft:potted_red_mushroom", "minecraft:red_mushroom"),
    ("minecraft:potted_brown_mushroom", "minecraft:brown_mushroom"),
    ("minecraft:potted_dead_bush", "minecraft:dead_bush"),
    ("minecraft:potted_cactus", "minecraft:cactus"),
    ("minecraft:potted_bamboo", "minecraft:bamboo"),
    ("minecraft:potted_crimson_fungus", "minecraft:crimson_fungus"),
    ("minecraft:potted_warped_fungus", "minecraft:warped_fungus"),
    ("minecraft:potted_crimson_roots", "minecraft:crimson_roots"),
    ("minecraft:potted_warped_roots", "minecraft:warped_roots"),
    ("minecraft:potted_azalea_bush", "minecraft:azalea"),
    ("minecraft:potted_flowering_azalea_bush", "minecraft:flowering_azalea"),
    ("minecraft:potted_open_eyeblossom", "minecraft:open_eyeblossom"),
    ("minecraft:potted_closed_eyeblossom", "minecraft:closed_eyeblossom"),
];

/// `FlowerPotBlock.isEmpty()`: `potted == Blocks.AIR`, i.e. the plain flower pot.
fn flower_pot_is_empty(t: &Table, state: u16) -> bool {
    t.d.block(t.block_of(state)).name == "minecraft:flower_pot"
}

/// `FlowerPotBlock.updateShape(...)`
fn flower_pot_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    if direction == Direction::Down && !can_survive(lv, state, pos) {
        lv.t.air
    } else {
        state
    }
}

/// `FlowerPotBlock.useItemOn(itemStack, state, level, pos, player, hand, hitResult)`
fn flower_pot_use_item_on(c: &mut Client, state: u16, stack: &ItemStack, hand: Hand, hit: &UseHit) -> IResult {
    let t = Table::get(c.v);
    // POTTED_BY_CONTENT.getOrDefault(blockItem.getBlock(), AIR).defaultBlockState()
    let content = block_by_item(t, stack).map(|b| t.d.block(b).name);
    let new_pot = content.and_then(|name| potted_pairs(c.v).find(|(_, plant)| *plant == name)).map(|(pot, _)| *pot);
    let Some(new_pot) = new_pot else { return IResult::TryEmptyHand };
    if !flower_pot_is_empty(t, state) {
        return IResult::CONSUME;
    }
    level::set_block(c, hit.pos, t.default_of(new_pot), 3);
    // player.awardStat(POT_FLOWER): client statistic
    items::consume(c, hand, 1);
    IResult::SUCCESS
}

/// `FlowerPotBlock.useWithoutItem(state, level, pos, player, hitResult)`
fn flower_pot_use_without_item(c: &mut Client, state: u16, hit: &UseHit) -> IResult {
    let t = Table::get(c.v);
    if flower_pot_is_empty(t, state) {
        return IResult::CONSUME;
    }
    let pot_name = t.d.block(t.block_of(state)).name;
    let Some((_, plant)) = potted_pairs(c.v).find(|(pot, _)| *pot == pot_name) else { return IResult::CONSUME };
    // new ItemStack(this.potted); player.addItem(plant) or else player.drop(plant, false) (client: swing)
    let plant_stack = item_stack_of(t.d, plant);
    if !inventory_add(c, plant_stack) {
        swing(c, Hand::Main);
    }
    level::set_block(c, hit.pos, t.default_of("minecraft:flower_pot"), 3);
    IResult::SUCCESS
}

// ---------------------------------------------------------------------------------------------
// RespawnAnchorBlock (Block)
// ---------------------------------------------------------------------------------------------

/// `RespawnAnchorBlock.charge(sourceEntity, level, pos, state)`: one more charge (sound and
/// game event are client effects without packets).
fn respawn_charge(c: &mut Client, state: u16, pos: BlockPos) {
    let t = Table::get(c.v);
    let charges = t.get_int(state, "charges");
    level::set_block(c, pos, t.with_int(state, "charges", charges + 1), 3);
}

/// `RespawnAnchorBlock.useItemOn(itemStack, state, level, pos, player, hand, hitResult)`
fn respawn_use_item_on(c: &mut Client, state: u16, stack: &ItemStack, hand: Hand, hit: &UseHit) -> IResult {
    let t = Table::get(c.v);
    let can_be_charged = t.get_int(state, "charges") < 4;
    if items::item_is(c, stack, "minecraft:glowstone") && can_be_charged {
        respawn_charge(c, state, hit.pos);
        items::consume(c, hand, 1);
        return IResult::SUCCESS;
    }
    let off_is_fuel = {
        let off = crate::interact::hand::held(c, Hand::Off).clone();
        items::item_is(c, &off, "minecraft:glowstone")
    };
    if hand == Hand::Main && off_is_fuel && can_be_charged {
        IResult::Pass
    } else {
        IResult::TryEmptyHand
    }
}

/// `RespawnAnchorBlock.useWithoutItem(state, level, pos, player, hitResult)`: the spawn point and
/// the explosion are server-side; the client only answers.
fn respawn_use_without_item(c: &mut Client, state: u16, _hit: &UseHit) -> IResult {
    let t = Table::get(c.v);
    if t.get_int(state, "charges") == 0 {
        IResult::Pass
    } else {
        IResult::CONSUME
    }
}

// ---------------------------------------------------------------------------------------------
// BeehiveBlock (BaseEntityBlock)
// ---------------------------------------------------------------------------------------------

/// `BeehiveBlock.getStateForPlacement(context)`
fn beehive_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    Some(t.with_dir(t.default_state(block), "facing", ctx.horizontal_direction().opposite()))
}

/// `BeehiveBlock.updateShape(...)`: next to fire the hive empties its bees (server-side entities:
/// nothing changes on the client), then `super` leaves the state unchanged.
fn beehive_update_shape(lv: &Lv, state: u16, _pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, neighbour_state: u16) -> u16 {
    if lv.t.instance_of(neighbour_state, "FireBlock") {
        // SEAM block entity: BeehiveBlockEntity.emptyAllLivingFromHive releases bees (server only)
    }
    state
}

/// `BeehiveBlock.resetHoneyLevel(level, state, pos)`
fn beehive_reset_honey_level(c: &mut Client, state: u16, pos: BlockPos) {
    let t = Table::get(c.v);
    level::set_block(c, pos, t.with_int(state, "honey_level", 0), 3);
}

/// `BeehiveBlock.useItemOn(itemStack, state, level, pos, player, hand, hitResult)`
fn beehive_use_item_on(c: &mut Client, state: u16, stack: &ItemStack, hand: Hand, hit: &UseHit) -> IResult {
    let t = Table::get(c.v);
    let honey_level = t.get_int(state, "honey_level");
    let mut hive_emptied = false;
    if honey_level >= 5 {
        // `level instanceof ServerLevel && SHEARS` is server-only; the glass bottle branch runs here
        if items::item_is(c, stack, "minecraft:glass_bottle") {
            // itemStack.shrink(1): the stack in hand, without the creative exemption of consume()
            crate::interact::hand::held_mut(c, hand).shrink(1);
            // playSound skipped
            let honey_bottle = item_stack_of(t.d, "minecraft:honey_bottle");
            if crate::interact::hand::held(c, hand).is_empty() {
                crate::interact::hand::set_held(c, hand, honey_bottle);
            } else if !inventory_add(c, honey_bottle.clone()) {
                // player.drop(new ItemStack(HONEY_BOTTLE), false): client swing only
                swing(c, Hand::Main);
            }
            hive_emptied = true;
            // gameEvent FLUID_PICKUP and the stat: server/event only
        }
    }
    if hive_emptied {
        // if (!CampfireBlock.isSmokeyPos(level, pos)) { if (hiveContainsBees) angerNearbyBees; releaseBees... }
        // BeehiveBlockEntity has no update packet, so the client hive is always empty: no bee is angered or released here
        let _smokey = Lv::new(c).map(|lv| is_smokey_pos(&lv, hit.pos)).unwrap_or(false);
        // resetHoneyLevel(level, state, pos) on both branches
        beehive_reset_honey_level(c, state, hit.pos);
        return IResult::SUCCESS;
    }
    IResult::TryEmptyHand
}

// ---------------------------------------------------------------------------------------------
// ChiseledBookShelfBlock (BaseEntityBlock, SelectableSlotContainer 2 x 3)
// ---------------------------------------------------------------------------------------------

/// `ChiseledBookShelfBlock.getStateForPlacement(context)`
fn bookshelf_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    Some(t.with_dir(t.default_state(block), "facing", ctx.horizontal_direction().opposite()))
}

/// `ChiseledBookShelfBlock.useItemOn(...)`
fn bookshelf_use_item_on(c: &mut Client, state: u16, stack: &ItemStack, _hand: Hand, hit: &UseHit) -> IResult {
    let t = Table::get(c.v);
    // level.getBlockEntity(pos) instanceof ChiseledBookShelfBlockEntity, else PASS
    if c.interact.block_entities.get(hit.pos).is_none() {
        return IResult::Pass;
    }
    if !items::item_in_tag(c, stack, "bookshelf_books") {
        return IResult::TryEmptyHand;
    }
    let Some(slot) = hit_slot(hit, t.get_dir(state, "facing"), 2, 3) else { return IResult::Pass };
    if t.get_bool(state, &format!("slot_{slot}_occupied")) {
        return IResult::TryEmptyHand;
    }
    // addBook: everything is inside `!level.isClientSide()`
    IResult::SUCCESS
}

/// `ChiseledBookShelfBlock.useWithoutItem(...)`
fn bookshelf_use_without_item(c: &mut Client, state: u16, hit: &UseHit) -> IResult {
    let t = Table::get(c.v);
    // level.getBlockEntity(pos) instanceof ChiseledBookShelfBlockEntity, else PASS
    if c.interact.block_entities.get(hit.pos).is_none() {
        return IResult::Pass;
    }
    let Some(slot) = hit_slot(hit, t.get_dir(state, "facing"), 2, 3) else { return IResult::Pass };
    if !t.get_bool(state, &format!("slot_{slot}_occupied")) {
        return IResult::CONSUME;
    }
    // removeBook: `!level.isClientSide()` only
    IResult::SUCCESS
}

// ---------------------------------------------------------------------------------------------
// DecoratedPotBlock (BaseEntityBlock)
// ---------------------------------------------------------------------------------------------

/// `DecoratedPotBlock.getStateForPlacement(context)`
fn decorated_pot_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let water = lv.fluid_is_water(ctx.clicked_pos());
    let s = t.with_dir(t.default_state(block), "facing", ctx.horizontal_direction());
    let s = t.with_bool(s, "waterlogged", water);
    Some(t.with_bool(s, "cracked", false))
}

/// `DecoratedPotBlock.updateShape(...)`: the water tick is server-only; `super` leaves it unchanged.
fn decorated_pot_update_shape(_lv: &Lv, state: u16, _pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    state
}

/// `DecoratedPotBlock.useItemOn(...)`: with its block entity present the client answers SUCCESS
/// before anything else (`if (level.isClientSide()) return SUCCESS`).
fn decorated_pot_use_item_on(c: &mut Client, _state: u16, _stack: &ItemStack, _hand: Hand, hit: &UseHit) -> IResult {
    // level.getBlockEntity(pos) instanceof DecoratedPotBlockEntity, else PASS
    if c.interact.block_entities.get(hit.pos).is_none() {
        return IResult::Pass;
    }
    IResult::SUCCESS
}

/// `DecoratedPotBlock.useWithoutItem(...)`: the wobble is a client animation and the insert-fail
/// sound / game event have no packets.
fn decorated_pot_use_without_item(c: &mut Client, _state: u16, hit: &UseHit) -> IResult {
    // level.getBlockEntity(pos) instanceof DecoratedPotBlockEntity, else PASS
    if c.interact.block_entities.get(hit.pos).is_none() {
        return IResult::Pass;
    }
    IResult::SUCCESS
}

// ---------------------------------------------------------------------------------------------
// ShelfBlock (BaseEntityBlock, SelectableSlotContainer 1 x 3)
// ---------------------------------------------------------------------------------------------

/// `ShelfBlock.getStateForPlacement(context)`
fn shelf_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let pos = ctx.clicked_pos();
    let s = t.with_dir(t.default_state(block), "facing", ctx.horizontal_direction().opposite());
    let s = t.with_bool(s, "powered", lv.has_neighbor_signal(pos));
    Some(t.with_bool(s, "waterlogged", lv.fluid_is_water(pos)))
}

/// `ShelfBlock.updateShape(...)`: the water tick is server-only; `super` leaves it unchanged.
fn shelf_update_shape(_lv: &Lv, state: u16, _pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    state
}

/// `ShelfBlock.useItemOn(...)`: the client only decides between PASS and SUCCESS from the held item;
/// the swap happens on the server.
fn shelf_use_item_on(c: &mut Client, state: u16, _stack: &ItemStack, hand: Hand, hit: &UseHit) -> IResult {
    let t = Table::get(c.v);
    // level.getBlockEntity(pos) instanceof ShelfBlockEntity && hand != OFF_HAND, else PASS
    if c.interact.block_entities.get(hit.pos).is_none() || hand == Hand::Off {
        return IResult::Pass;
    }
    if hit_slot(hit, t.get_dir(state, "facing"), 1, 3).is_none() {
        return IResult::Pass;
    }
    if crate::interact::hand::main_hand(c).is_empty() {
        IResult::Pass
    } else if c.v >= Version::V26_3 {
        // 26.3: the client answers CONSUME (no swing); 26.2 answered SUCCESS
        IResult::CONSUME
    } else {
        IResult::SUCCESS
    }
}

// ---------------------------------------------------------------------------------------------
// PumpkinBlock (Block)
// ---------------------------------------------------------------------------------------------

/// `PumpkinBlock.useItemOn(...)`: shears carve the pumpkin; the client only answers SUCCESS.
fn pumpkin_use_item_on(c: &mut Client, _state: u16, stack: &ItemStack, _hand: Hand, _hit: &UseHit) -> IResult {
    if !items::item_is(c, stack, "minecraft:shears") {
        return IResult::TryEmptyHand;
    }
    // the carved pumpkin is set on the server (ServerLevel branch); the client returns SUCCESS
    IResult::SUCCESS
}

// ---------------------------------------------------------------------------------------------
// CopperGolemStatueBlock (BaseEntityBlock) and WeatheringCopperGolemStatueBlock
// ---------------------------------------------------------------------------------------------

/// `CopperGolemStatueBlock.getStateForPlacement(context)`
fn statue_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let s = t.with_dir(t.default_state(block), "facing", ctx.horizontal_direction().opposite());
    Some(t.with_bool(s, "waterlogged", lv.fluid_is_water(ctx.clicked_pos())))
}

/// `CopperGolemStatueBlock.updateShape(...)`: the water tick is server-only; `super` leaves it unchanged.
fn statue_update_shape(_lv: &Lv, state: u16, _pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    state
}

/// `CopperGolemStatueBlock.updatePose(level, state, pos, player)`: the next pose
/// (`Pose.getNextPose()`: STANDING, SITTING, RUNNING, STAR, then STANDING again).
fn statue_update_pose(c: &mut Client, state: u16, pos: BlockPos) {
    let t = Table::get(c.v);
    // the playSound and gameEvent are client effects without packets
    level::set_block(c, pos, t.cycle(state, "copper_golem_pose"), 3);
}

/// `CopperGolemStatueBlock.useItemOn(...)`
fn statue_use_item_on(c: &mut Client, state: u16, stack: &ItemStack, _hand: Hand, hit: &UseHit) -> IResult {
    if items::item_in_tag(c, stack, "axes") {
        return IResult::Pass;
    }
    statue_update_pose(c, state, hit.pos);
    IResult::SUCCESS
}

/// `WeatheringCopperGolemStatueBlock.useItemOn(...)`: the unaffected statue can be broken with an
/// axe (the golem spawns; the entity is not modelled on the client); the other branches only
/// change the pose.
fn weathering_statue_use_item_on(c: &mut Client, state: u16, stack: &ItemStack, _hand: Hand, hit: &UseHit) -> IResult {
    // level.getBlockEntity(pos) instanceof CopperGolemStatueBlockEntity, else PASS
    if c.interact.block_entities.get(hit.pos).is_none() {
        return IResult::Pass;
    }
    let t = Table::get(c.v);
    if !items::item_in_tag(c, stack, "axes") {
        if items::item_is(c, stack, "minecraft:honeycomb") {
            return IResult::Pass;
        }
        statue_update_pose(c, state, hit.pos);
        return IResult::SUCCESS;
    }
    // getAge() == UNAFFECTED: the copper golem statue without a weathering prefix
    if t.d.block(t.block_of(state)).name == "minecraft:copper_golem_statue" {
        // removeStatue(state) creates the golem; hurtAndBreak is server-only; addFreshEntity is
        // not modelled on the client; removeBlock(pos, false) is the client-visible change
        remove_block(c, hit.pos, state);
        return IResult::SUCCESS;
    }
    IResult::Pass
}

// ---------------------------------------------------------------------------------------------
// VaultBlock (BaseEntityBlock)
// ---------------------------------------------------------------------------------------------

/// `VaultBlock.getStateForPlacement(context)`
fn vault_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    Some(t.with_dir(t.default_state(block), "facing", ctx.horizontal_direction().opposite()))
}

/// `VaultBlock.useItemOn(...)`: an active vault takes the key on the server (SUCCESS_SERVER here).
fn vault_use_item_on(c: &mut Client, state: u16, stack: &ItemStack, _hand: Hand, _hit: &UseHit) -> IResult {
    let t = Table::get(c.v);
    if !stack.is_empty() && t.prop_is(state, "vault_state", "active") {
        return IResult::SUCCESS_SERVER;
    }
    IResult::TryEmptyHand
}
