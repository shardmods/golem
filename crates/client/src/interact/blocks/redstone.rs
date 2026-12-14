//! Batch "redstone" (ported from ref/src/26.2/net/minecraft/world/level/block): DiodeBlock RepeaterBlock ComparatorBlock ObserverBlock PistonBaseBlock PistonHeadBlock DispenserBlock HopperBlock CrafterBlock NoteBlock DaylightDetectorBlock RedstoneLampBlock TntBlock RedStoneOreBlock TargetBlock PoweredBlock SculkSensorBlock CalibratedSculkSensorBlock SculkShriekerBlock LecternBlock.

use super::{BlockClass, Lv, UseHit};
use crate::client::Client;
use crate::interact::hand::Hand;
use crate::interact::items;
use crate::interact::level;
use crate::interact::place::PlaceCtx;
use crate::interact::result::IResult;
use crate::interact::world::{dir_name, Table};
use golem::data::SupportType;
use golem_math::direction::Axis;
use golem_math::{BlockPos, Direction};
use golem_proto::item::ItemStack;

pub(super) const CLASSES: &[BlockClass] = &[
    BlockClass {
        name: "DiodeBlock",
        get_state_for_placement: Some(diode_get_state_for_placement),
        can_survive: Some(diode_can_survive),
        set_placed_by: Some(diode_set_placed_by),
        get_signal: Some(diode_get_signal),
        get_direct_signal: Some(diode_get_direct_signal),
        own_signal: Some(diode_own_signal),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "RepeaterBlock",
        get_state_for_placement: Some(repeater_get_state_for_placement),
        update_shape: Some(repeater_update_shape),
        use_without_item: Some(repeater_use_without_item),
        ..BlockClass::EMPTY
    },
    BlockClass { name: "ComparatorBlock", update_shape: Some(comparator_update_shape), use_without_item: Some(comparator_use_without_item), ..BlockClass::EMPTY },
    BlockClass {
        name: "ObserverBlock",
        get_state_for_placement: Some(observer_get_state_for_placement),
        update_shape: Some(observer_update_shape),
        get_signal: Some(observer_get_signal),
        get_direct_signal: Some(observer_get_direct_signal),
        own_signal: Some(observer_own_signal),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "PistonBaseBlock",
        get_state_for_placement: Some(piston_base_get_state_for_placement),
        set_placed_by: Some(piston_base_set_placed_by),
        ..BlockClass::EMPTY
    },
    BlockClass { name: "PistonHeadBlock", can_survive: Some(piston_head_can_survive), update_shape: Some(piston_head_update_shape), ..BlockClass::EMPTY },
    BlockClass {
        name: "DispenserBlock",
        get_state_for_placement: Some(dispenser_get_state_for_placement),
        use_without_item: Some(dispenser_use_without_item),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "HopperBlock",
        get_state_for_placement: Some(hopper_get_state_for_placement),
        use_without_item: Some(hopper_use_without_item),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "CrafterBlock",
        get_state_for_placement: Some(crafter_get_state_for_placement),
        set_placed_by: Some(crafter_set_placed_by),
        use_without_item: Some(crafter_use_without_item),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "NoteBlock",
        get_state_for_placement: Some(note_get_state_for_placement),
        update_shape: Some(note_update_shape),
        use_without_item: Some(note_use_without_item),
        use_item_on: Some(note_use_item_on),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "DaylightDetectorBlock",
        use_without_item: Some(daylight_use_without_item),
        own_signal: Some(daylight_own_signal),
        ..BlockClass::EMPTY
    },
    BlockClass { name: "RedstoneLampBlock", get_state_for_placement: Some(lamp_get_state_for_placement), ..BlockClass::EMPTY },
    BlockClass { name: "TntBlock", use_item_on: Some(tnt_use_item_on), ..BlockClass::EMPTY },
    BlockClass { name: "RedStoneOreBlock", use_item_on: Some(ore_use_item_on), attack: Some(ore_attack), ..BlockClass::EMPTY },
    BlockClass { name: "TargetBlock", own_signal: Some(target_own_signal), ..BlockClass::EMPTY },
    BlockClass { name: "PoweredBlock", own_signal: Some(powered_own_signal), ..BlockClass::EMPTY },
    BlockClass {
        name: "SculkSensorBlock",
        get_state_for_placement: Some(sculk_get_state_for_placement),
        update_shape: Some(sculk_update_shape),
        get_direct_signal: Some(sculk_get_direct_signal),
        own_signal: Some(sculk_own_signal),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "CalibratedSculkSensorBlock",
        get_state_for_placement: Some(calibrated_get_state_for_placement),
        get_signal: Some(calibrated_get_signal),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "SculkShriekerBlock",
        get_state_for_placement: Some(shrieker_get_state_for_placement),
        update_shape: Some(shrieker_update_shape),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "LecternBlock",
        get_state_for_placement: Some(lectern_get_state_for_placement),
        use_without_item: Some(lectern_use_without_item),
        use_item_on: Some(lectern_use_item_on),
        get_direct_signal: Some(lectern_get_direct_signal),
        own_signal: Some(lectern_own_signal),
        ..BlockClass::EMPTY
    },
];

// ---------------------------------------------------------------------------------------------
// Shared helpers of the diode family (DiodeBlock and the methods its subclasses override).
// Methods that Java overrides in a subclass are dispatched here on the state's class.
// ---------------------------------------------------------------------------------------------

fn is_diode(lv: &Lv, state: u16) -> bool {
    // DiodeBlock.isDiode(state): state.getBlock() instanceof DiodeBlock
    lv.t.instance_of(state, "DiodeBlock")
}

/// `DiodeBlock.canSurviveOn(level, neighborPos, neighborState)`
fn diode_can_survive_on(lv: &Lv, neighbour_state: u16) -> bool {
    lv.t.face_sturdy(neighbour_state, Direction::Up, SupportType::Rigid)
}

/// `DiodeBlock.getInputSignal(level, pos, state)`
fn diode_input_signal(lv: &Lv, state: u16, pos: BlockPos) -> i32 {
    let direction = lv.t.get_dir(state, "facing");
    let target_pos = pos.relative(direction);
    let input = lv.get_signal(target_pos, direction);
    if input >= 15 {
        return input;
    }
    let target_state = lv.get(target_pos);
    let wire = if lv.t.is_block(target_state, "minecraft:redstone_wire") { lv.t.get_int(target_state, "power") } else { 0 };
    input.max(wire)
}

/// `DiodeBlock.sideInputDiodesOnly()`: only RepeaterBlock overrides it, to true.
fn diode_side_input_diodes_only(lv: &Lv, state: u16) -> bool {
    lv.t.instance_of(state, "RepeaterBlock")
}

/// `SignalGetter.getControlInputSignal(pos, direction, onlyDiodes)`
fn get_control_input_signal(lv: &Lv, pos: BlockPos, direction: Direction, only_diodes: bool) -> i32 {
    let state = lv.get(pos);
    if only_diodes {
        if is_diode(lv, state) {
            lv.get_direct_signal(pos, direction)
        } else {
            0
        }
    } else if lv.t.is_block(state, "minecraft:redstone_block") {
        15
    } else if lv.t.is_block(state, "minecraft:redstone_wire") {
        lv.t.get_int(state, "power")
    } else if lv.t.flags(state).is_signal_source() {
        lv.get_direct_signal(pos, direction)
    } else {
        0
    }
}

/// `DiodeBlock.getAlternateSignal(level, pos, state)`
fn diode_alternate_signal(lv: &Lv, state: u16, pos: BlockPos) -> i32 {
    let direction = lv.t.get_dir(state, "facing");
    let clock_wise = direction.clockwise();
    let counter_clock_wise = direction.counter_clockwise();
    let side_input_diodes_only = diode_side_input_diodes_only(lv, state);
    get_control_input_signal(lv, pos.relative(clock_wise), clock_wise, side_input_diodes_only)
        .max(get_control_input_signal(lv, pos.relative(counter_clock_wise), counter_clock_wise, side_input_diodes_only))
}

/// `DiodeBlock.getOutputSignal(level, pos, state)`: 15, except ComparatorBlock (its block entity's
/// output signal).
fn diode_output_signal(lv: &Lv, state: u16, pos: BlockPos) -> i32 {
    if lv.t.instance_of(state, "ComparatorBlock") {
        // ComparatorBlock.getOutputSignal: `getBlockEntity(pos) instanceof ComparatorBlockEntity be ? be.getOutputSignal() : 0`
        lv.block_entity(pos).map_or(0, |be| be.comparator_output)
    } else {
        15
    }
}

/// `RepeaterBlock.isLocked(level, pos, state)` (the other diodes never are).
fn diode_is_locked(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    lv.t.instance_of(state, "RepeaterBlock") && diode_alternate_signal(lv, state, pos) > 0
}

/// `DiodeBlock.getStateForPlacement(context)`
fn diode_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    Some(lv.t.with_dir(lv.t.default_state(block), "facing", ctx.horizontal_direction().opposite()))
}

/// `DiodeBlock.canSurvive(state, level, pos)`
fn diode_can_survive(lv: &Lv, _state: u16, pos: BlockPos) -> bool {
    let below_pos = pos.below();
    diode_can_survive_on(lv, lv.get(below_pos))
}

/// `DiodeBlock.setPlacedBy(level, pos, state, by, itemStack)`: `if (shouldTurnOn) level.scheduleTick(pos, this, 1)`.
/// scheduleTick does nothing on the client, so nothing is done here.
fn diode_set_placed_by(_c: &mut Client, _pos: BlockPos, _state: u16, _stack: &ItemStack) {}

/// `DiodeBlock.getSignal(state, level, pos, direction)`
fn diode_get_signal(lv: &Lv, state: u16, pos: BlockPos, direction: Direction) -> i32 {
    if lv.t.prop_is(state, "facing", dir_name(direction)) {
        lv.own_signal(state, pos)
    } else {
        0
    }
}

/// `DiodeBlock.getDirectSignal(state, level, pos, direction)`: `state.getSignal(level, pos, direction)`
fn diode_get_direct_signal(lv: &Lv, state: u16, pos: BlockPos, direction: Direction) -> i32 {
    lv.state_signal(state, pos, direction)
}

/// `DiodeBlock.ownSignal(state, level, pos)`
fn diode_own_signal(lv: &Lv, state: u16, pos: BlockPos) -> i32 {
    if lv.t.get_bool(state, "powered") {
        diode_output_signal(lv, state, pos)
    } else {
        0
    }
}

// ---------------------------------------------------------------------------------------------
// RepeaterBlock
// ---------------------------------------------------------------------------------------------

/// `RepeaterBlock.getStateForPlacement(context)`
fn repeater_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let state = diode_get_state_for_placement(lv, block, ctx)?;
    let locked = diode_is_locked(lv, state, ctx.clicked_pos());
    Some(lv.t.with_bool(state, "locked", locked))
}

/// `RepeaterBlock.updateShape(...)`. The `!isClientSide()` branch (LOCKED update) is server only,
/// so on the client this is the `super.updateShape` (unchanged state) or AIR.
fn repeater_update_shape(lv: &Lv, state: u16, _pos: BlockPos, direction: Direction, _neighbour_pos: BlockPos, neighbour_state: u16) -> u16 {
    if direction == Direction::Down && !diode_can_survive_on(lv, neighbour_state) {
        lv.t.air
    } else {
        state
    }
}

/// `RepeaterBlock.useWithoutItem(state, level, pos, player, hitResult)`
fn repeater_use_without_item(c: &mut Client, state: u16, hit: &UseHit) -> IResult {
    let Some(lv) = Lv::new(c) else { return IResult::Pass };
    if !lv.may_build() {
        return IResult::Pass;
    }
    let new_state = lv.t.cycle(state, "delay");
    level::set_block(c, hit.pos, new_state, 3);
    IResult::SUCCESS
}

// ---------------------------------------------------------------------------------------------
// ComparatorBlock
// ---------------------------------------------------------------------------------------------

/// `ComparatorBlock.getInputSignal(level, pos, state)` (override of DiodeBlock's)
fn comparator_input_signal(lv: &Lv, state: u16, pos: BlockPos) -> i32 {
    let mut result_signal = diode_input_signal(lv, state, pos);
    let direction = lv.t.get_dir(state, "facing");
    let target_pos = pos.relative(direction);
    let target_state = lv.get(target_pos);
    if has_analog_output_signal(lv, target_state) {
        result_signal = analog_output_signal(lv, target_state, target_pos, direction.opposite());
    } else if result_signal < 15 && lv.t.flags(target_state).is_redstone_conductor() {
        let target_pos = target_pos.relative(direction);
        let target_state = lv.get(target_pos);
        // SEAM entity: getItemFrame(level, direction, targetPos) (item frames are not tracked);
        // without an item frame only the target block's analog signal counts.
        if has_analog_output_signal(lv, target_state) {
            result_signal = analog_output_signal(lv, target_state, target_pos, direction.opposite());
        }
    }
    result_signal
}

/// `BlockState.hasAnalogOutputSignal()` for the classes of this batch. The analog outputs of other
/// classes are not in the class table (framework gap, see the report).
fn has_analog_output_signal(lv: &Lv, state: u16) -> bool {
    ["DispenserBlock", "HopperBlock", "CrafterBlock", "LecternBlock", "SculkSensorBlock"].iter().any(|c| lv.t.instance_of(state, c))
}

/// `BlockState.getAnalogOutputSignal(level, pos, direction)` for the classes of this batch. Every
/// value reads a block entity: a freshly placed, empty one is assumed.
fn analog_output_signal(_lv: &Lv, _state: u16, _pos: BlockPos, _direction: Direction) -> i32 {
    // SEAM block entity: DispenserBlockEntity / HopperBlockEntity (redstone signal of the
    // container), CrafterBlockEntity.getRedstoneSignal(), LecternBlockEntity.getRedstoneSignal()
    // (only with HAS_BOOK), SculkSensorBlockEntity.getLastVibrationFrequency() (only ACTIVE).
    0
}

/// `ComparatorBlock.calculateOutputSignal(level, pos, state)`
fn comparator_calculate_output_signal(lv: &Lv, state: u16, pos: BlockPos) -> i32 {
    let input_signal = comparator_input_signal(lv, state, pos);
    if input_signal == 0 {
        return 0;
    }
    let alternate_signal = diode_alternate_signal(lv, state, pos);
    if alternate_signal > input_signal {
        0
    } else if lv.t.prop_is(state, "mode", "subtract") {
        input_signal - alternate_signal
    } else {
        input_signal
    }
}

/// `ComparatorBlock.shouldTurnOn(level, pos, state)` (override of DiodeBlock's)
fn comparator_should_turn_on(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let input = comparator_input_signal(lv, state, pos);
    if input == 0 {
        return false;
    }
    let side_input = diode_alternate_signal(lv, state, pos);
    if input > side_input {
        true
    } else {
        input == side_input && lv.t.prop_is(state, "mode", "compare")
    }
}

/// `ComparatorBlock.updateShape(...)`
fn comparator_update_shape(lv: &Lv, state: u16, _pos: BlockPos, direction: Direction, _neighbour_pos: BlockPos, neighbour_state: u16) -> u16 {
    if direction == Direction::Down && !diode_can_survive_on(lv, neighbour_state) {
        lv.t.air
    } else {
        state
    }
}

/// `ComparatorBlock.useWithoutItem(state, level, pos, player, hitResult)`
fn comparator_use_without_item(c: &mut Client, state: u16, hit: &UseHit) -> IResult {
    let pos = hit.pos;
    let (block_state, new_state) = {
        let Some(lv) = Lv::new(c) else { return IResult::Pass };
        if !lv.may_build() {
            return IResult::Pass;
        }
        (lv.t.block_of(state), lv.t.cycle(state, "mode"))
    };
    // playSound(COMPARATOR_CLICK): client sound, not ported
    level::set_block(c, pos, new_state, 2);
    let placed = Lv::new(c).map(|lv| lv.t.block_of(lv.get(pos)) == block_state).unwrap_or(false);
    // 26.2 (and 26.3): `if (level.getBlockState(pos).is(this)) refreshOutputState(...)`.
    // 26.1.2 calls `refreshOutputState` unconditionally after `setBlock`.
    if placed || c.v == golem_proto::Version::V26_1 {
        comparator_refresh_output_state(c, pos, new_state);
    }
    IResult::SUCCESS
}

/// `ComparatorBlock.refreshOutputState(level, pos, state)`
fn comparator_refresh_output_state(c: &mut Client, pos: BlockPos, state: u16) {
    let (output_value, old_value, source_on, is_on, mode_compare) = {
        let Some(lv) = Lv::new(c) else { return };
        let output_value = comparator_calculate_output_signal(&lv, state, pos);
        // `blockEntity instanceof ComparatorBlockEntity`: oldValue = getOutputSignal(); setOutputSignal(outputValue) below
        let old_value = lv.block_entity(pos).map_or(0, |be| be.comparator_output);
        (
            output_value,
            old_value,
            comparator_should_turn_on(&lv, state, pos),
            lv.t.get_bool(state, "powered"),
            lv.t.prop_is(state, "mode", "compare"),
        )
    };
    if let Some(be) = c.interact.block_entities.get_mut(pos) {
        be.comparator_output = output_value;
    }
    if old_value != output_value || mode_compare {
        if is_on && !source_on {
            level::set_block(c, pos, Table::get(c.v).with_bool(state, "powered", false), 2);
        } else if !is_on && source_on {
            level::set_block(c, pos, Table::get(c.v).with_bool(state, "powered", true), 2);
        }
        // updateNeighborsInFront: neighbour updates are server side (empty on the client level)
    }
}

// ---------------------------------------------------------------------------------------------
// ObserverBlock
// ---------------------------------------------------------------------------------------------

/// `ObserverBlock.getStateForPlacement(context)`: `setValue(FACING, getNearestLookingDirection().getOpposite().getOpposite())`
fn observer_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    Some(lv.t.with_dir(lv.t.default_state(block), "facing", ctx.nearest_looking_direction()))
}

/// `ObserverBlock.updateShape(...)`: `startSignal` schedules a tick (server only); the result is
/// `super.updateShape`, the unchanged state.
fn observer_update_shape(_lv: &Lv, state: u16, _pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    state
}

/// `ObserverBlock.getSignal(state, level, pos, direction)`
fn observer_get_signal(lv: &Lv, state: u16, pos: BlockPos, direction: Direction) -> i32 {
    if lv.t.prop_is(state, "facing", dir_name(direction)) {
        lv.own_signal(state, pos)
    } else {
        0
    }
}

/// `ObserverBlock.getDirectSignal(state, level, pos, direction)`
fn observer_get_direct_signal(lv: &Lv, state: u16, pos: BlockPos, direction: Direction) -> i32 {
    lv.state_signal(state, pos, direction)
}

/// `ObserverBlock.ownSignal(state, level, pos)`
fn observer_own_signal(lv: &Lv, state: u16, _pos: BlockPos) -> i32 {
    if lv.t.get_bool(state, "powered") {
        15
    } else {
        0
    }
}

// ---------------------------------------------------------------------------------------------
// PistonBaseBlock / PistonHeadBlock
// ---------------------------------------------------------------------------------------------

/// `PistonBaseBlock.getStateForPlacement(context)`
fn piston_base_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let s = lv.t.with_dir(lv.t.default_state(block), "facing", ctx.nearest_looking_direction().opposite());
    Some(lv.t.with_bool(s, "extended", false))
}

/// `PistonBaseBlock.setPlacedBy(...)`: `if (!level.isClientSide()) checkIfExtend(...)`: server only.
fn piston_base_set_placed_by(_c: &mut Client, _pos: BlockPos, _state: u16, _stack: &ItemStack) {}

/// `PistonHeadBlock.isFittingBase(armState, potentialBase)`
fn piston_is_fitting_base(lv: &Lv, arm_state: u16, potential_base: u16) -> bool {
    let t = lv.t;
    let base_block = if t.prop_is(arm_state, "type", "normal") { "minecraft:piston" } else { "minecraft:sticky_piston" };
    t.is_block(potential_base, base_block) && t.get_bool(potential_base, "extended") && t.get_dir(potential_base, "facing") == t.get_dir(arm_state, "facing")
}

/// `PistonHeadBlock.canSurvive(state, level, pos)`
fn piston_head_can_survive(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let facing = lv.t.get_dir(state, "facing");
    let base = lv.get(pos.relative(facing.opposite()));
    piston_is_fitting_base(lv, state, base) || (lv.t.is_block(base, "minecraft:moving_piston") && lv.t.get_dir(base, "facing") == facing)
}

/// `PistonHeadBlock.updateShape(...)`
fn piston_head_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    if direction.opposite() == lv.t.get_dir(state, "facing") && !super::can_survive(lv, state, pos) {
        lv.t.air
    } else {
        state
    }
}

// ---------------------------------------------------------------------------------------------
// DispenserBlock / HopperBlock / CrafterBlock
// ---------------------------------------------------------------------------------------------

/// `DispenserBlock.getStateForPlacement(context)`
fn dispenser_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    Some(lv.t.with_dir(lv.t.default_state(block), "facing", ctx.nearest_looking_direction().opposite()))
}

/// `DispenserBlock.useWithoutItem(...)`: the menu is opened on the server only.
fn dispenser_use_without_item(_c: &mut Client, _state: u16, _hit: &UseHit) -> IResult {
    IResult::SUCCESS
}

/// `HopperBlock.getStateForPlacement(context)`
fn hopper_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let direction = ctx.clicked_face().opposite();
    let facing = if direction.axis() == Axis::Y { Direction::Down } else { direction };
    let s = lv.t.with_dir(lv.t.default_state(block), "facing", facing);
    Some(lv.t.with_bool(s, "enabled", true))
}

/// `HopperBlock.useWithoutItem(...)`: the menu is opened on the server only.
fn hopper_use_without_item(_c: &mut Client, _state: u16, _hit: &UseHit) -> IResult {
    IResult::SUCCESS
}

/// `CrafterBlock.getStateForPlacement(context)`
fn crafter_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let nearest_looking_direction = ctx.nearest_looking_direction().opposite();
    let vertical_direction = match nearest_looking_direction {
        Direction::Down => ctx.horizontal_direction().opposite(),
        Direction::Up => ctx.horizontal_direction(),
        _ => Direction::Up,
    };
    // FrontAndTop.fromFrontAndTop(front, top): serialized as "<front>_<top>"
    let orientation = format!("{}_{}", dir_name(nearest_looking_direction), dir_name(vertical_direction));
    let s = lv.t.with(lv.t.default_state(block), "orientation", &orientation);
    Some(lv.t.with_bool(s, "triggered", lv.has_neighbor_signal(ctx.clicked_pos())))
}

/// `CrafterBlock.setPlacedBy(...)`: `if (triggered) level.scheduleTick(pos, this, 4)`: scheduleTick is server only.
fn crafter_set_placed_by(_c: &mut Client, _pos: BlockPos, _state: u16, _stack: &ItemStack) {}

/// `CrafterBlock.useWithoutItem(...)`: the menu is opened on the server only.
fn crafter_use_without_item(_c: &mut Client, _state: u16, _hit: &UseHit) -> IResult {
    IResult::SUCCESS
}

// ---------------------------------------------------------------------------------------------
// NoteBlock
// ---------------------------------------------------------------------------------------------

/// `NoteBlockInstrument.worksAboveNoteBlock()`: every instrument but the BASE_BLOCK ones (mob heads, custom head).
fn instrument_works_above_note_block(instrument: &str) -> bool {
    matches!(instrument, "zombie" | "skeleton" | "creeper" | "dragon" | "wither_skeleton" | "piglin" | "custom_head")
}

/// `BlockState.instrument()` of a block state (dumped from the game: data/state_facts_<ver>.txt).
fn block_instrument(lv: &Lv, state: u16) -> &'static str {
    lv.t.instrument(state)
}

/// `NoteBlock.setInstrument(level, position, state)`
fn note_set_instrument(lv: &Lv, pos: BlockPos, state: u16) -> u16 {
    let instrument_above = block_instrument(lv, lv.get(pos.above()));
    if instrument_works_above_note_block(instrument_above) {
        return lv.t.with(state, "instrument", instrument_above);
    }
    let instrument_below = block_instrument(lv, lv.get(pos.below()));
    let new_below = if instrument_works_above_note_block(instrument_below) { "harp" } else { instrument_below };
    lv.t.with(state, "instrument", new_below)
}

/// `NoteBlock.getStateForPlacement(context)`
fn note_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    Some(note_set_instrument(lv, ctx.clicked_pos(), lv.t.default_state(block)))
}

/// `NoteBlock.updateShape(...)`: the instrument follows the blocks above and below (Y neighbours).
fn note_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    if direction.axis() == Axis::Y {
        note_set_instrument(lv, pos, state)
    } else {
        state
    }
}

/// `NoteBlock.useWithoutItem(...)`: the note is cycled on the server only.
fn note_use_without_item(_c: &mut Client, _state: u16, _hit: &UseHit) -> IResult {
    IResult::SUCCESS
}

/// `NoteBlock.useItemOn(...)`: PASS for the top-only instruments clicked on their top face, else `Block.useItemOn`.
fn note_use_item_on(c: &mut Client, _state: u16, stack: &ItemStack, _hand: Hand, hit: &UseHit) -> IResult {
    // ItemTags.NOTE_BLOCK_TOP_INSTRUMENTS = bind("noteblock_top_instruments") (same in 26.1.2, 26.2, 26.3)
    if items::item_in_tag(c, stack, "noteblock_top_instruments") && hit.direction == Direction::Up {
        IResult::Pass
    } else {
        IResult::TryEmptyHand
    }
}

// ---------------------------------------------------------------------------------------------
// DaylightDetectorBlock / RedstoneLampBlock / TntBlock / RedStoneOreBlock / TargetBlock / PoweredBlock
// ---------------------------------------------------------------------------------------------

/// `DaylightDetectorBlock.useWithoutItem(...)`: `!player.mayBuild()` gives `super` (PASS); otherwise
/// the inverted flag is cycled on the server only and the result is SUCCESS.
fn daylight_use_without_item(c: &mut Client, _state: u16, _hit: &UseHit) -> IResult {
    let Some(lv) = Lv::new(c) else { return IResult::Pass };
    if !lv.may_build() {
        return IResult::Pass;
    }
    IResult::SUCCESS
}

/// `DaylightDetectorBlock.ownSignal(...)`
fn daylight_own_signal(lv: &Lv, state: u16, _pos: BlockPos) -> i32 {
    lv.t.get_int(state, "power")
}

/// `RedstoneLampBlock.getStateForPlacement(context)`
fn lamp_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    Some(lv.t.with_bool(lv.t.default_state(block), "lit", lv.has_neighbor_signal(ctx.clicked_pos())))
}

/// `TntBlock.useItemOn(...)`: flint and steel / fire charge prime the TNT on the server only (the
/// client answers SUCCESS); other items go to `Block.useItemOn` (TRY_WITH_EMPTY_HAND).
fn tnt_use_item_on(c: &mut Client, _state: u16, stack: &ItemStack, _hand: Hand, _hit: &UseHit) -> IResult {
    if !items::item_is(c, stack, "minecraft:flint_and_steel") && !items::item_is(c, stack, "minecraft:fire_charge") {
        return IResult::TryEmptyHand;
    }
    // prime(level, pos, player) needs a ServerLevel: false on the client, so nothing else happens.
    IResult::SUCCESS
}

/// `RedStoneOreBlock.useItemOn(...)`: the particles and `interact` (LIT) are client-side only in
/// `level.isClientSide()`, which makes the result depend on the held block item and the placement.
fn ore_use_item_on(c: &mut Client, _state: u16, stack: &ItemStack, hand: Hand, hit: &UseHit) -> IResult {
    let Some(lv) = Lv::new(c) else { return IResult::Pass };
    // `itemStack.getItem() instanceof BlockItem && new BlockPlaceContext(...).canPlace()`
    let is_block_item = items::is_block_item(c.v, stack.item);
    if is_block_item && PlaceCtx::new(&lv, hand, stack.clone(), *hit).can_place(&lv) {
        IResult::Pass
    } else {
        IResult::SUCCESS
    }
}

/// `RedStoneOreBlock.attack(state, level, pos, player)`: `interact(state, level, pos)` (particles,
/// then `if (!LIT) level.setBlock(pos, state.setValue(LIT, true), 3)`), then `super.attack` (nothing).
fn ore_attack(c: &mut Client, state: u16, pos: BlockPos) {
    let t = crate::interact::world::Table::get(c.v);
    if !t.get_bool(state, "lit") {
        crate::interact::level::set_block(c, pos, t.with_bool(state, "lit", true), 3);
    }
}

/// `TargetBlock.ownSignal(...)`
fn target_own_signal(lv: &Lv, state: u16, _pos: BlockPos) -> i32 {
    lv.t.get_int(state, "power")
}

/// `PoweredBlock.ownSignal(...)`
fn powered_own_signal(_lv: &Lv, _state: u16, _pos: BlockPos) -> i32 {
    15
}

// ---------------------------------------------------------------------------------------------
// SculkSensorBlock / CalibratedSculkSensorBlock / SculkShriekerBlock
// ---------------------------------------------------------------------------------------------

/// `SculkSensorBlock.getStateForPlacement(context)`
fn sculk_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let pos = ctx.clicked_pos();
    Some(lv.t.with_bool(lv.t.default_state(block), "waterlogged", lv.fluid_is_water(pos)))
}

/// `SculkSensorBlock.updateShape(...)`: the waterlogged water tick is server side; the result is
/// `super.updateShape`, the unchanged state.
fn sculk_update_shape(_lv: &Lv, state: u16, _pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    state
}

/// `SculkSensorBlock.getDirectSignal(state, level, pos, direction)`
fn sculk_get_direct_signal(lv: &Lv, state: u16, pos: BlockPos, direction: Direction) -> i32 {
    if direction == Direction::Up {
        lv.state_signal(state, pos, direction)
    } else {
        0
    }
}

/// `SculkSensorBlock.ownSignal(state, level, pos)`
fn sculk_own_signal(lv: &Lv, state: u16, _pos: BlockPos) -> i32 {
    lv.t.get_int(state, "power")
}

/// `CalibratedSculkSensorBlock.getStateForPlacement(context)`: `super` plus FACING.
fn calibrated_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let s = sculk_get_state_for_placement(lv, block, ctx)?;
    Some(lv.t.with_dir(s, "facing", ctx.horizontal_direction()))
}

/// `CalibratedSculkSensorBlock.getSignal(state, level, pos, direction)`: `super.ownSignal` (the
/// sensor's own power) except on the facing side.
fn calibrated_get_signal(lv: &Lv, state: u16, pos: BlockPos, direction: Direction) -> i32 {
    if direction != lv.t.get_dir(state, "facing") {
        sculk_own_signal(lv, state, pos)
    } else {
        0
    }
}

/// `SculkShriekerBlock.getStateForPlacement(context)`
fn shrieker_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    Some(lv.t.with_bool(lv.t.default_state(block), "waterlogged", lv.fluid_is_water(ctx.clicked_pos())))
}

/// `SculkShriekerBlock.updateShape(...)`: the waterlogged water tick is server side; `super` = unchanged.
fn shrieker_update_shape(_lv: &Lv, state: u16, _pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    state
}

// ---------------------------------------------------------------------------------------------
// LecternBlock
// ---------------------------------------------------------------------------------------------

/// `LecternBlock.getStateForPlacement(context)`: the book flag is read on the server only, so the
/// client always has `HAS_BOOK` false here.
fn lectern_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let s = lv.t.with_dir(lv.t.default_state(block), "facing", ctx.horizontal_direction().opposite());
    Some(lv.t.with_bool(s, "has_book", false))
}

/// `LecternBlock.useWithoutItem(...)`: with a book the screen opens on the server only (SUCCESS); without one CONSUME.
fn lectern_use_without_item(c: &mut Client, state: u16, _hit: &UseHit) -> IResult {
    let has_book = Table::get(c.v).get_bool(state, "has_book");
    if has_book {
        IResult::SUCCESS
    } else {
        IResult::CONSUME
    }
}

/// `LecternBlock.useItemOn(...)`
fn lectern_use_item_on(c: &mut Client, state: u16, stack: &ItemStack, hand: Hand, _hit: &UseHit) -> IResult {
    let t = Table::get(c.v);
    if t.get_bool(state, "has_book") {
        IResult::TryEmptyHand
    } else if items::item_in_tag(c, stack, "lectern_books") {
        // tryPlaceBook: no book yet, so the client only answers true (the book goes in on the server)
        IResult::SUCCESS
    } else if stack.is_empty() && matches!(hand, Hand::Main) {
        IResult::Pass
    } else {
        IResult::TryEmptyHand
    }
}

/// `LecternBlock.getDirectSignal(state, level, pos, direction)`
fn lectern_get_direct_signal(lv: &Lv, state: u16, _pos: BlockPos, direction: Direction) -> i32 {
    if direction == Direction::Up && lv.t.get_bool(state, "powered") {
        15
    } else {
        0
    }
}

/// `LecternBlock.ownSignal(state, level, pos)`
fn lectern_own_signal(lv: &Lv, state: u16, _pos: BlockPos) -> i32 {
    if lv.t.get_bool(state, "powered") {
        15
    } else {
        0
    }
}
