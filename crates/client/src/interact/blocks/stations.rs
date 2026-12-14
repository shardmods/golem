//! Batch "stations" (ported from ref/src/26.2/net/minecraft/world/level/block): ChestBlock CopperChestBlock TrappedChestBlock EnderChestBlock ShulkerBoxBlock BeaconBlock BrewingStandBlock EnchantingTableBlock CartographyTableBlock SmithingTableBlock StonecutterBlock LoomBlock AnvilBlock CommandBlock StructureBlock JigsawBlock TestBlock TestInstanceBlock MovingPistonBlock LightBlock BarrierBlock JukeboxBlock DragonEggBlock.
//!
//! Client side only: every server branch (`level instanceof ServerLevel`, `!level.isClientSide()`)
//! is skipped, and so are sounds, particles, stats and scheduled ticks.

use super::containers::{facing_horizontal_opposite, facing_nearest_looking_opposite, success};
use super::{BlockClass, Lv, UseHit};
use crate::client::Client;
use crate::interact::destroy::can_use_game_master_blocks;
use crate::interact::hand::Hand;
use crate::interact::level;
use crate::interact::place::PlaceCtx;
use crate::interact::result::IResult;
use crate::interact::world::{dir_name, Table};
use golem::nbt::Tag;
use golem_item::{Kind, Value};
use golem_math::{BlockPos, Direction};
use golem_proto::item::ItemStack;
use golem_proto::Version;

pub(super) const CLASSES: &[BlockClass] = &[
    // AbstractChestBlock declares no methods of its own (it only declares the abstract `combine`).
    BlockClass { name: "AbstractChestBlock", ..BlockClass::EMPTY },
    BlockClass {
        name: "ChestBlock",
        get_state_for_placement: Some(chest_get_state_for_placement),
        update_shape: Some(chest_update_shape),
        use_without_item: Some(success),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "CopperChestBlock",
        get_state_for_placement: Some(copper_get_state_for_placement),
        update_shape: Some(copper_update_shape),
        ..BlockClass::EMPTY
    },
    // 26.1.2 overrides getSignal(state, level, pos, direction); 26.2 ownSignal. Same value either way.
    BlockClass {
        name: "TrappedChestBlock",
        get_signal: Some(trapped_get_signal),
        own_signal: Some(trapped_own_signal),
        get_direct_signal: Some(trapped_get_direct_signal),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "EnderChestBlock",
        get_state_for_placement: Some(ender_get_state_for_placement),
        update_shape: Some(ender_update_shape),
        use_without_item: Some(ender_use_without_item),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "ShulkerBoxBlock",
        get_state_for_placement: Some(shulker_get_state_for_placement),
        use_without_item: Some(success),
        ..BlockClass::EMPTY
    },
    BlockClass { name: "BeaconBlock", use_without_item: Some(success), ..BlockClass::EMPTY },
    BlockClass { name: "BrewingStandBlock", use_without_item: Some(success), ..BlockClass::EMPTY },
    BlockClass { name: "EnchantingTableBlock", use_without_item: Some(success), ..BlockClass::EMPTY },
    BlockClass { name: "CartographyTableBlock", use_without_item: Some(success), ..BlockClass::EMPTY },
    BlockClass { name: "SmithingTableBlock", use_without_item: Some(success), ..BlockClass::EMPTY },
    BlockClass {
        name: "StonecutterBlock",
        get_state_for_placement: Some(facing_horizontal_opposite),
        use_without_item: Some(success),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "LoomBlock",
        get_state_for_placement: Some(facing_horizontal_opposite),
        use_without_item: Some(success),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "AnvilBlock",
        get_state_for_placement: Some(anvil_get_state_for_placement),
        use_without_item: Some(success),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "CommandBlock",
        get_state_for_placement: Some(facing_nearest_looking_opposite),
        set_placed_by: Some(command_set_placed_by),
        use_without_item: Some(command_use_without_item),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "StructureBlock",
        set_placed_by: Some(structure_set_placed_by),
        use_without_item: Some(structure_use_without_item),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "JigsawBlock",
        get_state_for_placement: Some(jigsaw_get_state_for_placement),
        use_without_item: Some(jigsaw_use_without_item),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "TestBlock",
        get_state_for_placement: Some(test_get_state_for_placement),
        use_without_item: Some(test_use_without_item),
        // 26.1.2 overrides getSignal(state, level, pos, direction) (no ownSignal); 26.2 ownSignal
        get_signal: Some(test_get_signal),
        own_signal: Some(test_own_signal),
        ..BlockClass::EMPTY
    },
    BlockClass { name: "TestInstanceBlock", use_without_item: Some(test_instance_use_without_item), ..BlockClass::EMPTY },
    BlockClass { name: "MovingPistonBlock", use_without_item: Some(moving_piston_use_without_item), ..BlockClass::EMPTY },
    BlockClass { name: "LightBlock", update_shape: Some(light_update_shape), use_without_item: Some(light_use_without_item), ..BlockClass::EMPTY },
    BlockClass {
        name: "BarrierBlock",
        update_shape: Some(barrier_update_shape),
        get_state_for_placement: Some(barrier_get_state_for_placement),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "JukeboxBlock",
        set_placed_by: Some(jukebox_set_placed_by),
        use_without_item: Some(jukebox_use_without_item),
        use_item_on: Some(jukebox_use_item_on),
        // 26.1.2 overrides getSignal(state, level, pos, direction); 26.2 ownSignal
        get_signal: Some(jukebox_get_signal),
        own_signal: Some(jukebox_own_signal),
        ..BlockClass::EMPTY
    },
    BlockClass { name: "DragonEggBlock", use_without_item: Some(dragon_egg_use_without_item), ..BlockClass::EMPTY },
];

// ---- chests -------------------------------------------------------------------------------

/// `ChestBlock.getConnectedDirection(state)` (static): LEFT turns clockwise, otherwise counter-clockwise.
fn connected_direction(t: &Table, state: u16) -> Direction {
    let facing = t.get_dir(state, "facing");
    if t.prop_is(state, "type", "left") {
        facing.clockwise()
    } else {
        facing.counter_clockwise()
    }
}

/// `ChestType.getOpposite()` for LEFT / RIGHT.
fn opposite_chest_type(ty: &str) -> &'static str {
    match ty {
        "left" => "right",
        "right" => "left",
        _ => "single",
    }
}

/// `CopperChestBlock` (and its subclass WeatheringCopperChestBlock) instance check for a block id.
fn is_copper_chest_block(lv: &Lv, block: u32) -> bool {
    lv.t.instance_of(lv.t.default_state(block), "CopperChestBlock")
}

/// `ChestBlock.chestCanConnectTo(blockState)`, virtual on the block `block` itself:
/// the plain chest connects to its own block; CopperChestBlock overrides it with the copper-chest tag.
fn chest_can_connect_to(lv: &Lv, block: u32, neighbour: u16) -> bool {
    if is_copper_chest_block(lv, block) {
        lv.in_tag(neighbour, "copper_chests") && lv.t.has_prop(neighbour, "type")
    } else {
        lv.t.block_of(neighbour) == block
    }
}

/// `ChestBlock.candidatePartnerFacing(level, pos, neighbourDirection)` (private).
fn candidate_partner_facing(lv: &Lv, block: u32, pos: BlockPos, neighbour_direction: Direction) -> Option<Direction> {
    let state = lv.get(pos.relative(neighbour_direction));
    if chest_can_connect_to(lv, block, state) && lv.t.prop_is(state, "type", "single") {
        Some(lv.t.get_dir(state, "facing"))
    } else {
        None
    }
}

/// `ChestBlock.getChestType(level, pos, facingDirection)` (protected).
fn get_chest_type(lv: &Lv, block: u32, pos: BlockPos, facing_direction: Direction) -> &'static str {
    if Some(facing_direction) == candidate_partner_facing(lv, block, pos, facing_direction.clockwise()) {
        "left"
    } else if Some(facing_direction) == candidate_partner_facing(lv, block, pos, facing_direction.counter_clockwise()) {
        "right"
    } else {
        "single"
    }
}

/// `ChestBlock.getStateForPlacement(context)`
fn chest_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let mut ty: &'static str = "single";
    let mut facing_direction = ctx.horizontal_direction().opposite();
    let replaced_fluid_is_water = lv.fluid_is_water(ctx.clicked_pos());
    let secondary_use = ctx.is_secondary_use_active();
    let clicked_face = ctx.clicked_face();
    if clicked_face.axis().is_horizontal() && secondary_use {
        if let Some(neighbour_facing) = candidate_partner_facing(lv, block, ctx.clicked_pos(), clicked_face.opposite()) {
            if neighbour_facing.axis() != clicked_face.axis() {
                facing_direction = neighbour_facing;
                ty = if facing_direction.counter_clockwise() == clicked_face.opposite() { "right" } else { "left" };
            }
        }
    }

    if ty == "single" && !secondary_use {
        ty = get_chest_type(lv, block, ctx.clicked_pos(), facing_direction);
    }

    let s = t.default_state(block);
    let s = t.with_dir(s, "facing", facing_direction);
    let s = t.with(s, "type", ty);
    Some(t.with_bool(s, "waterlogged", replaced_fluid_is_water))
}

/// `ChestBlock.updateShape(state, level, ticks, pos, directionToNeighbour, neighbourPos, neighbourState, random)`
/// The scheduled water tick (waterlogged) is server-side and skipped; `super.updateShape` leaves the state as is.
fn chest_update_shape(lv: &Lv, state: u16, _pos: BlockPos, direction_to_neighbour: Direction, _neighbour_pos: BlockPos, neighbour_state: u16) -> u16 {
    let t = lv.t;
    let block = t.block_of(state);
    if chest_can_connect_to(lv, block, neighbour_state) && direction_to_neighbour.axis().is_horizontal() {
        let neighbour_type = t.prop(neighbour_state, "type").unwrap_or("single");
        if t.prop_is(state, "type", "single")
            && neighbour_type != "single"
            && t.get_dir(state, "facing") == t.get_dir(neighbour_state, "facing")
            && connected_direction(t, neighbour_state) == direction_to_neighbour.opposite()
        {
            return t.with(state, "type", opposite_chest_type(neighbour_type));
        }
    } else if connected_direction(t, state) == direction_to_neighbour {
        return t.with(state, "type", "single");
    }
    state
}

// ChestBlock.useWithoutItem: `if (level instanceof ServerLevel)` opens the menu; the client returns SUCCESS (`success`).

// ---- copper chests -----------------------------------------------------------------------

/// Block name of a state without the `minecraft:` namespace.
fn bare_name(t: &Table, state: u16) -> String {
    let full: &str = &t.d.state_block(state as u32).name;
    full.strip_prefix("minecraft:").unwrap_or(full).to_string()
}

/// `WeatheringCopper.WeatherState.ordinal()` of a copper block, read from its name.
fn copper_weather(t: &Table, state: u16) -> u8 {
    let name = bare_name(t, state);
    let name = name.strip_prefix("waxed_").unwrap_or(&name);
    if name.starts_with("oxidized_") {
        3
    } else if name.starts_with("weathered_") {
        2
    } else if name.starts_with("exposed_") {
        1
    } else {
        0
    }
}

/// `CopperChestBlock.isWaxed()`: the waxed variants are the `waxed_` blocks.
fn copper_waxed(t: &Table, state: u16) -> bool {
    bare_name(t, state).starts_with("waxed_")
}

/// `BlockState.withPropertiesOf(source)` (`Block.withPropertiesOf`): the default state of `block`
/// with every property that `source` and `block` share copied over.
fn with_properties_of(t: &Table, block: u32, source: u16) -> u16 {
    let mut s = t.default_state(block);
    let sb = t.d.state_block(source as u32);
    for p in t.d.block_props(sb) {
        if let Some(v) = t.prop(source, &p.name) {
            if t.has_prop(s, &p.name) {
                s = t.with(s, &p.name, v);
            }
        }
    }
    s
}

/// `CopperChestBlock.unwaxBlock(copperChestBlock, state)`: the waxed block's unwaxed twin with the
/// same properties; the state itself when it is not waxed or has no twin.
fn unwax_block(t: &Table, state: u16) -> u16 {
    if !copper_waxed(t, state) {
        return state;
    }
    let bare = bare_name(t, state);
    let unwaxed = bare.strip_prefix("waxed_").unwrap_or(&bare);
    match t.block_id(&format!("minecraft:{unwaxed}")) {
        Some(b) => with_properties_of(t, b, state),
        None => state,
    }
}

/// `CopperChestBlock.getLeastOxidizedChestOfConnectedBlocks(state, level, pos)` (private static).
fn least_oxidized_chest_of_connected_blocks(lv: &Lv, state: u16, pos: BlockPos) -> u16 {
    let t = lv.t;
    let connected_state = lv.get(pos.relative(connected_direction(t, state)));
    if !t.prop_is(state, "type", "single") && is_copper_chest_block(lv, t.block_of(state)) && is_copper_chest_block(lv, t.block_of(connected_state)) {
        let mut updated_block_state = state;
        let mut connected_predicted_block_state = connected_state;
        if copper_waxed(t, state) != copper_waxed(t, connected_state) {
            updated_block_state = unwax_block(t, state);
            connected_predicted_block_state = unwax_block(t, connected_state);
        }
        let least_oxidized_block = if copper_weather(t, state) <= copper_weather(t, connected_state) {
            t.block_of(updated_block_state)
        } else {
            t.block_of(connected_predicted_block_state)
        };
        with_properties_of(t, least_oxidized_block, updated_block_state)
    } else {
        state
    }
}

/// `CopperChestBlock.getStateForPlacement(context)`
fn copper_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let state = chest_get_state_for_placement(lv, block, ctx)?;
    Some(least_oxidized_chest_of_connected_blocks(lv, state, ctx.clicked_pos()))
}

/// `CopperChestBlock.updateShape(...)`
fn copper_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction_to_neighbour: Direction, neighbour_pos: BlockPos, neighbour_state: u16) -> u16 {
    let t = lv.t;
    let block_state = chest_update_shape(lv, state, pos, direction_to_neighbour, neighbour_pos, neighbour_state);
    if chest_can_connect_to(lv, t.block_of(state), neighbour_state) {
        let chest_type = t.prop(block_state, "type").unwrap_or("single");
        if chest_type != "single" && connected_direction(t, block_state) == direction_to_neighbour {
            return with_properties_of(t, t.block_of(neighbour_state), block_state);
        }
    }
    block_state
}

// ---- trapped chest ---------------------------------------------------------------------

/// `TrappedChestBlock.ownSignal(...)`: `Mth.clamp(ChestBlockEntity.getOpenCount(level, pos), 0, 15)`.
fn trapped_own_signal(_lv: &Lv, _state: u16, _pos: BlockPos) -> i32 {
    // the openers counter only counts on the server; the client block event (triggerEvent 1) moves the lid only, so 0
    0
}

/// `TrappedChestBlock.getSignal(state, level, pos, direction)` (26.1.2): the open count, as ownSignal.
fn trapped_get_signal(lv: &Lv, state: u16, pos: BlockPos, _direction: Direction) -> i32 {
    trapped_own_signal(lv, state, pos)
}

/// `TrappedChestBlock.getDirectSignal(...)`: only the UP side passes the block's own signal.
fn trapped_get_direct_signal(lv: &Lv, state: u16, pos: BlockPos, direction: Direction) -> i32 {
    if direction == Direction::Up {
        lv.state_signal(state, pos, direction)
    } else {
        0
    }
}

// ---- ender chest -----------------------------------------------------------------------

/// `EnderChestBlock.getStateForPlacement(context)`
fn ender_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let replaced_fluid_is_water = lv.fluid_is_water(ctx.clicked_pos());
    let s = t.with_dir(t.default_state(block), "facing", ctx.horizontal_direction().opposite());
    Some(t.with_bool(s, "waterlogged", replaced_fluid_is_water))
}

/// `EnderChestBlock.useWithoutItem(...)`: every branch returns SUCCESS; the menu opens on the server.
fn ender_use_without_item(_c: &mut Client, _state: u16, _hit: &UseHit) -> IResult {
    // With or without the EnderChestBlockEntity the answer is SUCCESS. The redstone-conductor check above the chest and the server-only menu branch do not change the result.
    IResult::SUCCESS
}

/// `EnderChestBlock.updateShape(...)`: the scheduled water tick is server-side; `super` leaves the state as is.
fn ender_update_shape(_lv: &Lv, state: u16, _pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    state
}

// ---- shulker box ------------------------------------------------------------------------

/// `ShulkerBoxBlock.getStateForPlacement(context)`
fn shulker_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    Some(lv.t.with_dir(lv.t.default_state(block), "facing", ctx.clicked_face()))
}

// ---- anvil -------------------------------------------------------------------------------

/// `AnvilBlock.getStateForPlacement(context)`: FACING is the horizontal direction turned clockwise.
fn anvil_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    Some(lv.t.with_dir(lv.t.default_state(block), "facing", ctx.horizontal_direction().clockwise()))
}

// ---- game master blocks (command, structure, jigsaw, test) ------------------------------

/// `block instanceof BlockEntity present && player.canUseGameMasterBlocks()`: SUCCESS, else PASS.
/// `StructureBlockEntity.usedBy` returns the same condition (its client side only opens the screen).
fn game_master_use_without_item(c: &mut Client) -> IResult {
    // SEAM block entity: the placed command / structure / jigsaw / test block entity is present.
    if can_use_game_master_blocks(c) {
        IResult::SUCCESS
    } else {
        IResult::Pass
    }
}

/// `CommandBlock.useWithoutItem(...)`
fn command_use_without_item(c: &mut Client, _state: u16, _hit: &UseHit) -> IResult {
    game_master_use_without_item(c)
}

/// `CommandBlock.setPlacedBy(...)`: everything is inside `level instanceof ServerLevel`; nothing on the client.
fn command_set_placed_by(_c: &mut Client, _pos: BlockPos, _state: u16, _stack: &ItemStack) {}

/// `StructureBlock.useWithoutItem(...)`
fn structure_use_without_item(c: &mut Client, _state: u16, _hit: &UseHit) -> IResult {
    game_master_use_without_item(c)
}

/// `StructureBlock.setPlacedBy(...)`: only `if (!level.isClientSide())` creates the block entity's author; nothing on the client.
fn structure_set_placed_by(_c: &mut Client, _pos: BlockPos, _state: u16, _stack: &ItemStack) {}

/// `JigsawBlock.getStateForPlacement(context)`: ORIENTATION = `FrontAndTop.fromFrontAndTop(front, top)`.
/// Its serialized names are `<front>_<top>` (`north_up`, `up_north`, ...).
fn jigsaw_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let front = ctx.clicked_face();
    let top = if front == Direction::Up || front == Direction::Down {
        ctx.horizontal_direction().opposite()
    } else {
        Direction::Up
    };
    let orientation = format!("{}_{}", dir_name(front), dir_name(top));
    Some(t.with(t.default_state(block), "orientation", &orientation))
}

/// `JigsawBlock.useWithoutItem(...)`
fn jigsaw_use_without_item(c: &mut Client, _state: u16, _hit: &UseHit) -> IResult {
    game_master_use_without_item(c)
}

// ---- test blocks -------------------------------------------------------------------------

/// `TestBlock.getStateForPlacement(context)`: MODE from the held item's BLOCK_STATE component.
/// An invalid value parses to null in Java, which `Table::with` also leaves unchanged.
fn test_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let mut to_place = t.default_state(block);
    if let Some(Value::BlockState(props)) = ctx.item.get(Kind::BlockState, lv.v()) {
        if let Some((_, mode)) = props.iter().find(|(name, _)| name == "mode") {
            to_place = t.with(to_place, "mode", mode);
        }
    }
    Some(to_place)
}

/// `TestBlock.useWithoutItem(...)`
fn test_use_without_item(c: &mut Client, _state: u16, _hit: &UseHit) -> IResult {
    game_master_use_without_item(c)
}

/// `TestBlock.getSignal(state, level, pos, direction)` (26.1.2): as ownSignal.
fn test_get_signal(lv: &Lv, state: u16, pos: BlockPos, _direction: Direction) -> i32 {
    test_own_signal(lv, state, pos)
}

/// `TestBlock.ownSignal(...)`: 0 unless MODE is START; a fresh block entity is not powered.
fn test_own_signal(lv: &Lv, state: u16, _pos: BlockPos) -> i32 {
    if !lv.t.prop_is(state, "mode", "start") {
        return 0;
    }
    // SEAM block entity: a fresh TestBlockEntity is not powered, so the signal is 0.
    0
}

/// `TestInstanceBlock.useWithoutItem(...)`
fn test_instance_use_without_item(c: &mut Client, _state: u16, _hit: &UseHit) -> IResult {
    game_master_use_without_item(c)
}

// ---- moving piston, light, barrier -----------------------------------------------------

/// `MovingPistonBlock.useWithoutItem(...)`: the removal branch is server-side only, so PASS on the client.
fn moving_piston_use_without_item(_c: &mut Client, _state: u16, _hit: &UseHit) -> IResult {
    IResult::Pass
}

/// `LightBlock.useWithoutItem(...)`: the level cycle runs on the server only; the client answers CONSUME.
fn light_use_without_item(_c: &mut Client, _state: u16, _hit: &UseHit) -> IResult {
    IResult::CONSUME
}

/// `LightBlock.updateShape(...)`: the scheduled water tick is server-side; `super` leaves the state as is.
fn light_update_shape(_lv: &Lv, state: u16, _pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour: u16) -> u16 {
    state
}

/// `BarrierBlock.updateShape(...)`: the scheduled water tick is server-side; `super` leaves the state as is.
fn barrier_update_shape(_lv: &Lv, state: u16, _pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    state
}

/// `BarrierBlock.getStateForPlacement(context)`: WATERLOGGED when the clicked position holds water.
fn barrier_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    Some(t.with_bool(t.default_state(block), "waterlogged", lv.fluid_is_water(ctx.clicked_pos())))
}

// ---- jukebox ----------------------------------------------------------------------------

/// `itemStack.get(BLOCK_ENTITY_DATA).contains(key)` (`TypedEntityData.contains`).
fn block_entity_data_has(stack: &ItemStack, v: Version, key: &str) -> bool {
    match stack.get(Kind::BlockEntityData, v) {
        Some(Value::EntityData(data)) => matches!(&data.tag, Tag::Compound(m) if m.iter().any(|(k, _)| k == key)),
        _ => false,
    }
}

/// `JukeboxBlock.setPlacedBy(...)`: `super` does nothing; a record in the item's block entity data sets HAS_RECORD.
fn jukebox_set_placed_by(c: &mut Client, pos: BlockPos, state: u16, stack: &ItemStack) {
    if block_entity_data_has(stack, c.v, "RecordItem") {
        let t = Table::get(c.v);
        level::set_block(c, pos, t.with_bool(state, "has_record", true), 2);
    }
}

/// `JukeboxBlock.useWithoutItem(...)`: pops the record out, which the client does only on the server.
fn jukebox_use_without_item(c: &mut Client, state: u16, hit: &UseHit) -> IResult {
    let t = Table::get(c.v);
    // state.getValue(HAS_RECORD) && level.getBlockEntity(pos) instanceof JukeboxBlockEntity
    if t.get_bool(state, "has_record") && c.interact.block_entities.get(hit.pos).is_some() {
        IResult::SUCCESS
    } else {
        IResult::Pass
    }
}

/// `JukeboxBlock.useItemOn(...)`: a song item goes into an empty jukebox. `JukeboxPlayable.tryInsertIntoJukebox`
/// inserts (and consumes) only on the server; the client answers SUCCESS without changing anything.
fn jukebox_use_item_on(c: &mut Client, state: u16, _stack: &ItemStack, hand: Hand, _hit: &UseHit) -> IResult {
    let t = Table::get(c.v);
    if t.get_bool(state, "has_record") {
        return IResult::TryEmptyHand;
    }
    let to_insert = crate::interact::hand::held(c, hand);
    // JukeboxPlayable.tryInsertIntoJukebox(level, pos, toInsert, player)
    if !to_insert.has(Kind::JukeboxPlayable, c.v) {
        return IResult::TryEmptyHand;
    }
    if t.is_block(state, "minecraft:jukebox") && !t.get_bool(state, "has_record") {
        IResult::SUCCESS
    } else {
        IResult::TryEmptyHand
    }
}

/// `JukeboxBlock.getSignal(state, level, pos, direction)` (26.1.2): as ownSignal.
fn jukebox_get_signal(lv: &Lv, state: u16, pos: BlockPos, _direction: Direction) -> i32 {
    jukebox_own_signal(lv, state, pos)
}

/// `JukeboxBlock.ownSignal(...)`: 15 while the block entity's song player is playing.
fn jukebox_own_signal(lv: &Lv, _state: u16, pos: BlockPos) -> i32 {
    // `getBlockEntity(pos) instanceof JukeboxBlockEntity jukebox && jukebox.getSongPlayer().isPlaying()`
    if lv.block_entity(pos).is_some_and(|be| be.jukebox_song.is_some()) {
        15
    } else {
        0
    }
}

// ---- dragon egg -------------------------------------------------------------------------

/// `DragonEggBlock.useWithoutItem(...)`: `teleport` moves the egg on the server; the client only shows particles.
fn dragon_egg_use_without_item(_c: &mut Client, _state: u16, _hit: &UseHit) -> IResult {
    IResult::SUCCESS
}
