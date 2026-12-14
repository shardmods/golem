//! Batch "attached" (ported from ref/src/26.2/net/minecraft/world/level/block): BaseTorchBlock WallTorchBlock RedstoneWallTorchBlock RedstoneTorchBlock LadderBlock LanternBlock FaceAttachedHorizontalDirectionalBlock ButtonBlock LeverBlock GrindstoneBlock TripWireHookBlock TripWireBlock VineBlock MultifaceBlock AmethystClusterBlock EndRodBlock LightningRodBlock ChainBlock RotatedPillarBlock.

use super::{can_be_replaced_default, can_survive, item_is_block_item, BlockClass, Lv, UseHit};
use crate::client::Client;
use crate::interact::level;
use crate::interact::place::PlaceCtx;
use crate::interact::result::IResult;
use crate::interact::world::{dir_by_name, dir_name, Table};
use golem::data::SupportType;
use golem_math::direction::Axis;
use golem_math::{BlockPos, Direction, VoxelShape};
use golem_proto::item::ItemStack;

pub(super) const CLASSES: &[BlockClass] = &[
    // BaseTorchBlock (abstract): updateShape:14 canSurvive:3
    BlockClass { name: "BaseTorchBlock", update_shape: Some(base_torch_update_shape), can_survive: Some(base_torch_can_survive), ..BlockClass::EMPTY },
    // WallTorchBlock: getStateForPlacement:18 canSurvive:3 updateShape:12
    BlockClass {
        name: "WallTorchBlock",
        get_state_for_placement: Some(wall_torch_get_state_for_placement),
        can_survive: Some(wall_torch_can_survive),
        update_shape: Some(facing_update_shape),
        ..BlockClass::EMPTY
    },
    // RedstoneWallTorchBlock: getStateForPlacement:4 canSurvive:3 updateShape:12 getSignal:3
    BlockClass {
        name: "RedstoneWallTorchBlock",
        get_state_for_placement: Some(redstone_wall_torch_get_state_for_placement),
        can_survive: Some(wall_torch_can_survive),
        update_shape: Some(facing_update_shape),
        get_signal: Some(redstone_wall_torch_get_signal),
        ..BlockClass::EMPTY
    },
    // RedstoneTorchBlock: getSignal:3 getDirectSignal:3 ownSignal:3
    BlockClass {
        name: "RedstoneTorchBlock",
        get_signal: Some(redstone_torch_get_signal),
        get_direct_signal: Some(redstone_torch_get_direct_signal),
        own_signal: Some(redstone_torch_own_signal),
        ..BlockClass::EMPTY
    },
    // LadderBlock: getStateForPlacement:24 canSurvive:4 updateShape:20
    BlockClass {
        name: "LadderBlock",
        get_state_for_placement: Some(ladder_get_state_for_placement),
        can_survive: Some(ladder_can_survive),
        update_shape: Some(facing_update_shape),
        ..BlockClass::EMPTY
    },
    // LanternBlock: getStateForPlacement:14 canSurvive:4 updateShape:18
    BlockClass {
        name: "LanternBlock",
        get_state_for_placement: Some(lantern_get_state_for_placement),
        can_survive: Some(lantern_can_survive),
        update_shape: Some(lantern_update_shape),
        ..BlockClass::EMPTY
    },
    // FaceAttachedHorizontalDirectionalBlock (abstract): getStateForPlacement:18 canSurvive:3 updateShape:14
    BlockClass {
        name: "FaceAttachedHorizontalDirectionalBlock",
        get_state_for_placement: Some(face_attached_get_state_for_placement),
        can_survive: Some(face_attached_can_survive),
        update_shape: Some(face_attached_update_shape),
        ..BlockClass::EMPTY
    },
    // ButtonBlock: useWithoutItem:10 getDirectSignal:3 ownSignal:3
    BlockClass {
        name: "ButtonBlock",
        use_without_item: Some(button_use_without_item),
        get_direct_signal: Some(face_attached_powered_direct_signal),
        own_signal: Some(face_attached_powered_own_signal),
        ..BlockClass::EMPTY
    },
    // LeverBlock: useWithoutItem:14 getDirectSignal:3 ownSignal:3
    BlockClass {
        name: "LeverBlock",
        use_without_item: Some(lever_use_without_item),
        get_direct_signal: Some(face_attached_powered_direct_signal),
        own_signal: Some(face_attached_powered_own_signal),
        ..BlockClass::EMPTY
    },
    // GrindstoneBlock: canSurvive:3 useWithoutItem:10
    BlockClass { name: "GrindstoneBlock", can_survive: Some(grindstone_can_survive), use_without_item: Some(grindstone_use_without_item), ..BlockClass::EMPTY },
    // TripWireHookBlock: getStateForPlacement:18 canSurvive:6 updateShape:14 setPlacedBy:3 getDirectSignal:7 ownSignal:3
    BlockClass {
        name: "TripWireHookBlock",
        get_state_for_placement: Some(trip_wire_hook_get_state_for_placement),
        can_survive: Some(trip_wire_hook_can_survive),
        update_shape: Some(facing_update_shape),
        set_placed_by: Some(trip_wire_hook_set_placed_by),
        get_direct_signal: Some(trip_wire_hook_get_direct_signal),
        own_signal: Some(trip_wire_hook_own_signal),
        ..BlockClass::EMPTY
    },
    // TripWireBlock: getStateForPlacement:9 updateShape:14
    BlockClass {
        name: "TripWireBlock",
        get_state_for_placement: Some(trip_wire_get_state_for_placement),
        update_shape: Some(trip_wire_update_shape),
        ..BlockClass::EMPTY
    },
    // VineBlock: getStateForPlacement:17 canBeReplaced:4 canSurvive:3 updateShape:17
    BlockClass {
        name: "VineBlock",
        get_state_for_placement: Some(vine_get_state_for_placement),
        can_be_replaced: Some(vine_can_be_replaced),
        can_survive: Some(vine_can_survive),
        update_shape: Some(vine_update_shape),
        ..BlockClass::EMPTY
    },
    // MultifaceBlock: getStateForPlacement:10 canBeReplaced:3 canSurvive:15 updateShape:22
    BlockClass {
        name: "MultifaceBlock",
        get_state_for_placement: Some(multiface_get_state_for_placement),
        can_be_replaced: Some(multiface_can_be_replaced),
        can_survive: Some(multiface_can_survive),
        update_shape: Some(multiface_update_shape),
        ..BlockClass::EMPTY
    },
    // GlowLichenBlock (MultifaceSpreadeableBlock): isValidBonemealTarget only; the rest is MultifaceBlock's
    BlockClass { name: "GlowLichenBlock", is_valid_bonemeal_target: Some(glow_lichen_is_valid_bonemeal_target), ..BlockClass::EMPTY },
    // AmethystClusterBlock: getStateForPlacement:5 canSurvive:5 updateShape:18
    BlockClass {
        name: "AmethystClusterBlock",
        get_state_for_placement: Some(amethyst_cluster_get_state_for_placement),
        can_survive: Some(amethyst_cluster_can_survive),
        update_shape: Some(facing_update_shape),
        ..BlockClass::EMPTY
    },
    // EndRodBlock: getStateForPlacement:7
    BlockClass { name: "EndRodBlock", get_state_for_placement: Some(end_rod_get_state_for_placement), ..BlockClass::EMPTY },
    // LightningRodBlock: getStateForPlacement:5 updateShape:16 getDirectSignal:3 ownSignal:3
    BlockClass {
        name: "LightningRodBlock",
        get_state_for_placement: Some(lightning_rod_get_state_for_placement),
        update_shape: Some(unchanged_update_shape),
        get_direct_signal: Some(lightning_rod_get_direct_signal),
        own_signal: Some(lightning_rod_own_signal),
        ..BlockClass::EMPTY
    },
    // ChainBlock: getStateForPlacement:5 updateShape:16
    BlockClass {
        name: "ChainBlock",
        get_state_for_placement: Some(chain_get_state_for_placement),
        update_shape: Some(unchanged_update_shape),
        ..BlockClass::EMPTY
    },
    // RotatedPillarBlock: getStateForPlacement:3
    BlockClass { name: "RotatedPillarBlock", get_state_for_placement: Some(rotated_pillar_get_state_for_placement), ..BlockClass::EMPTY },
];

// ---------------------------------------------------------------------------------------------
// Shared helpers (static helpers of the Java classes above, and framework gaps)
// ---------------------------------------------------------------------------------------------

/// `Block.canSupportCenter(level, pos, direction)`: as `Lv::can_support_center`, plus the
/// `BlockTags.UNSTABLE_BOTTOM_CENTER` case for `Direction.DOWN` that the framework leaves out.
fn can_support_center(lv: &Lv, pos: BlockPos, direction: Direction) -> bool {
    let state = lv.get(pos);
    if direction == Direction::Down && lv.in_tag(state, "unstable_bottom_center") {
        false
    } else {
        lv.face_sturdy(pos, direction, SupportType::Center)
    }
}


/// `pos.relative(direction, distance)`
fn relative_n(pos: BlockPos, d: Direction, n: i32) -> BlockPos {
    pos.offset(d.step_x() * n, d.step_y() * n, d.step_z() * n)
}

/// The state at `pos` of the client level (air outside the play phase). For the code that
/// mutates the level between reads, where a borrowed `Lv` cannot be kept.
fn state_at(c: &Client, pos: BlockPos) -> u16 {
    c.play.as_ref().map_or(0, |pl| pl.level.get(pos.x, pos.y, pos.z))
}

/// `updateShape` of blocks that answer air when `FACING` points at a neighbour that can no
/// longer hold them: `directionToNeighbour.getOpposite() == FACING && !canSurvive ? AIR : state`
/// (WallTorch, RedstoneWallTorch, Ladder, TripWireHook, AmethystCluster).
fn facing_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    if direction.opposite() == lv.t.get_dir(state, "facing") && !can_survive(lv, state, pos) {
        lv.t.air
    } else {
        state
    }
}

/// `Block.updateShape` default (no change), for the overrides that only schedule a water tick
/// on the server before calling `super`.
fn unchanged_update_shape(_lv: &Lv, state: u16, _pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    state
}

/// `RotatedPillarBlock.Axis` serialized name
fn axis_name(a: Axis) -> &'static str {
    match a {
        Axis::X => "x",
        Axis::Y => "y",
        Axis::Z => "z",
    }
}

// ---------------------------------------------------------------------------------------------
// BaseTorchBlock / WallTorchBlock / RedstoneWallTorchBlock / RedstoneTorchBlock
// ---------------------------------------------------------------------------------------------

/// `BaseTorchBlock.updateShape(...)`: `direction == DOWN && !canSurvive ? AIR : super` (`Block`: unchanged)
fn base_torch_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    if direction == Direction::Down && !can_survive(lv, state, pos) {
        lv.t.air
    } else {
        state
    }
}

/// `BaseTorchBlock.canSurvive(state, level, pos)`: `canSupportCenter(level, pos.below(), UP)`
fn base_torch_can_survive(lv: &Lv, _state: u16, pos: BlockPos) -> bool {
    can_support_center(lv, pos.below(), Direction::Up)
}

/// `WallTorchBlock.canSurvive(level, pos, facing)`: `level.getBlockState(pos.relative(facing.opposite())).isFaceSturdy(level, relativePos, facing)`
fn wall_torch_can_survive_facing(lv: &Lv, pos: BlockPos, facing: Direction) -> bool {
    let relative_pos = pos.relative(facing.opposite());
    lv.face_sturdy(relative_pos, facing, SupportType::Full)
}

/// `WallTorchBlock.canSurvive(state, level, pos)`
fn wall_torch_can_survive(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    wall_torch_can_survive_facing(lv, pos, lv.t.get_dir(state, "facing"))
}

/// `WallTorchBlock.getStateForPlacement(context)`
fn wall_torch_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let pos = ctx.clicked_pos();
    let mut state = t.default_state(block);
    for direction in ctx.nearest_looking_directions() {
        if direction.axis().is_horizontal() {
            let facing = direction.opposite();
            state = t.with_dir(state, "facing", facing);
            if can_survive(lv, state, pos) {
                return Some(state);
            }
        }
    }
    None
}

/// `RedstoneWallTorchBlock.getStateForPlacement(context)`: the wall torch's placement state, with `LIT` as default
fn redstone_wall_torch_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let wall_torch = t.block_id("minecraft:wall_torch")?;
    let state = wall_torch_get_state_for_placement(lv, wall_torch, ctx)?;
    Some(t.with_dir(t.default_state(block), "facing", t.get_dir(state, "facing")))
}

/// `RedstoneWallTorchBlock.getSignal(state, level, pos, direction)`: `FACING != direction ? ownSignal : 0`
fn redstone_wall_torch_get_signal(lv: &Lv, state: u16, pos: BlockPos, direction: Direction) -> i32 {
    if lv.t.get_dir(state, "facing") != direction {
        redstone_torch_own_signal(lv, state, pos)
    } else {
        0
    }
}

/// `RedstoneTorchBlock.getSignal(state, level, pos, direction)`: `UP != direction ? ownSignal : 0`
fn redstone_torch_get_signal(lv: &Lv, state: u16, pos: BlockPos, direction: Direction) -> i32 {
    if Direction::Up != direction {
        redstone_torch_own_signal(lv, state, pos)
    } else {
        0
    }
}

/// `RedstoneTorchBlock.getDirectSignal(state, level, pos, direction)`: `direction == DOWN ? state.getSignal(level, pos, direction) : 0`
fn redstone_torch_get_direct_signal(lv: &Lv, state: u16, pos: BlockPos, direction: Direction) -> i32 {
    if direction == Direction::Down {
        lv.state_signal(state, pos, direction)
    } else {
        0
    }
}

/// `RedstoneTorchBlock.ownSignal(state, level, pos)`: `LIT ? 15 : 0`
fn redstone_torch_own_signal(lv: &Lv, state: u16, _pos: BlockPos) -> i32 {
    if lv.t.get_bool(state, "lit") {
        15
    } else {
        0
    }
}

// ---------------------------------------------------------------------------------------------
// LadderBlock / LanternBlock
// ---------------------------------------------------------------------------------------------

/// `LadderBlock.canSurvive(state, level, pos)`: `canAttachTo(level, pos.relative(facing.opposite()), facing)`
fn ladder_can_survive(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let direction = lv.t.get_dir(state, "facing");
    lv.face_sturdy(pos.relative(direction.opposite()), direction, SupportType::Full)
}

/// `LadderBlock.getStateForPlacement(context)`
fn ladder_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    if !ctx.replacing_clicked_on_block() {
        let state = lv.get(ctx.clicked_pos().relative(ctx.clicked_face().opposite()));
        if t.block_of(state) == block && t.get_dir(state, "facing") == ctx.clicked_face() {
            return None;
        }
    }
    let mut state = t.default_state(block);
    let pos = ctx.clicked_pos();
    let replaced_water = lv.fluid_is_water(pos);
    for direction in ctx.nearest_looking_directions() {
        if direction.axis().is_horizontal() {
            state = t.with_dir(state, "facing", direction.opposite());
            if can_survive(lv, state, pos) {
                return Some(t.with_bool(state, "waterlogged", replaced_water));
            }
        }
    }
    None
}

/// `LanternBlock.getConnectedDirection(state)`: `HANGING ? DOWN : UP`
fn lantern_connected_direction(lv: &Lv, state: u16) -> Direction {
    if lv.t.get_bool(state, "hanging") {
        Direction::Down
    } else {
        Direction::Up
    }
}

/// `LanternBlock.getStateForPlacement(context)`
fn lantern_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let replaced_water = lv.fluid_is_water(ctx.clicked_pos());
    for direction in ctx.nearest_looking_directions() {
        if direction.axis() == Axis::Y {
            let state = t.with_bool(t.default_state(block), "hanging", direction == Direction::Up);
            if can_survive(lv, state, ctx.clicked_pos()) {
                return Some(t.with_bool(state, "waterlogged", replaced_water));
            }
        }
    }
    None
}

/// `LanternBlock.canSurvive(state, level, pos)`
fn lantern_can_survive(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let direction = lantern_connected_direction(lv, state).opposite();
    can_support_center(lv, pos.relative(direction), direction.opposite())
}

/// `LanternBlock.updateShape(...)`: `getConnectedDirection(state).getOpposite() == dir && !canSurvive ? AIR : super`
fn lantern_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    if lantern_connected_direction(lv, state).opposite() == direction && !can_survive(lv, state, pos) {
        lv.t.air
    } else {
        state
    }
}

// ---------------------------------------------------------------------------------------------
// FaceAttachedHorizontalDirectionalBlock and its subclasses
// ---------------------------------------------------------------------------------------------

/// `FaceAttachedHorizontalDirectionalBlock.getConnectedDirection(state)`: CEILING → DOWN, FLOOR → UP, else `FACING`
fn face_attached_connected_direction(lv: &Lv, state: u16) -> Direction {
    match lv.t.prop(state, "face") {
        Some("ceiling") => Direction::Down,
        Some("floor") => Direction::Up,
        _ => lv.t.get_dir(state, "facing"),
    }
}

/// `FaceAttachedHorizontalDirectionalBlock.canAttach(level, pos, direction)`
fn face_attached_can_attach(lv: &Lv, pos: BlockPos, direction: Direction) -> bool {
    let relative = pos.relative(direction);
    lv.face_sturdy(relative, direction.opposite(), SupportType::Full)
}

/// `FaceAttachedHorizontalDirectionalBlock.canSurvive(state, level, pos)`
fn face_attached_can_survive(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    face_attached_can_attach(lv, pos, face_attached_connected_direction(lv, state).opposite())
}

/// `FaceAttachedHorizontalDirectionalBlock.getStateForPlacement(context)`
fn face_attached_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    for direction in ctx.nearest_looking_directions() {
        let state = if direction.axis() == Axis::Y {
            let s = t.with(t.default_state(block), "face", if direction == Direction::Up { "ceiling" } else { "floor" });
            t.with_dir(s, "facing", ctx.horizontal_direction())
        } else {
            let s = t.with(t.default_state(block), "face", "wall");
            t.with_dir(s, "facing", direction.opposite())
        };
        if can_survive(lv, state, ctx.clicked_pos()) {
            return Some(state);
        }
    }
    None
}

/// `FaceAttachedHorizontalDirectionalBlock.updateShape(...)`
fn face_attached_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    if face_attached_connected_direction(lv, state).opposite() == direction && !can_survive(lv, state, pos) {
        lv.t.air
    } else {
        state
    }
}

/// `ButtonBlock.getDirectSignal` / `LeverBlock.getDirectSignal`: `POWERED && getConnectedDirection(state) == direction ? 15 : 0`
fn face_attached_powered_direct_signal(lv: &Lv, state: u16, _pos: BlockPos, direction: Direction) -> i32 {
    if lv.t.get_bool(state, "powered") && face_attached_connected_direction(lv, state) == direction {
        15
    } else {
        0
    }
}

/// `ButtonBlock.ownSignal` / `LeverBlock.ownSignal`: `POWERED ? 15 : 0`
fn face_attached_powered_own_signal(lv: &Lv, state: u16, _pos: BlockPos) -> i32 {
    if lv.t.get_bool(state, "powered") {
        15
    } else {
        0
    }
}

/// `ButtonBlock.useWithoutItem(state, level, pos, player, hitResult)`: a pressed button answers
/// CONSUME; otherwise `press` sets POWERED (the neighbour updates, sound, tick and game event are
/// server or sound work and are skipped on the client).
fn button_use_without_item(c: &mut Client, state: u16, hit: &UseHit) -> IResult {
    let t = Table::get(c.v);
    if t.get_bool(state, "powered") {
        return IResult::CONSUME;
    }
    // ButtonBlock.press: level.setBlock(pos, state.setValue(POWERED, true), 3)
    level::set_block(c, hit.pos, t.with_bool(state, "powered", true), 3);
    IResult::SUCCESS
}

/// `LeverBlock.useWithoutItem(...)`: on the client it only cycles POWERED for the particle; the
/// block is changed by the server, so the client answers SUCCESS without a block change.
fn lever_use_without_item(_c: &mut Client, _state: u16, _hit: &UseHit) -> IResult {
    IResult::SUCCESS
}

/// `GrindstoneBlock.canSurvive(...)`: always true
fn grindstone_can_survive(_lv: &Lv, _state: u16, _pos: BlockPos) -> bool {
    true
}

/// `GrindstoneBlock.useWithoutItem(...)`: opens a menu on the server only, answers SUCCESS
fn grindstone_use_without_item(_c: &mut Client, _state: u16, _hit: &UseHit) -> IResult {
    IResult::SUCCESS
}

// ---------------------------------------------------------------------------------------------
// TripWireHookBlock / TripWireBlock
// ---------------------------------------------------------------------------------------------

/// `TripWireHookBlock.canSurvive(state, level, pos)`
fn trip_wire_hook_can_survive(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let direction = lv.t.get_dir(state, "facing");
    let relative = pos.relative(direction.opposite());
    direction.axis().is_horizontal() && lv.face_sturdy(relative, direction, SupportType::Full)
}

/// `TripWireHookBlock.getStateForPlacement(context)`
fn trip_wire_hook_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let mut state = t.with_bool(t.with_bool(t.default_state(block), "powered", false), "attached", false);
    let pos = ctx.clicked_pos();
    for direction in ctx.nearest_looking_directions() {
        if direction.axis().is_horizontal() {
            state = t.with_dir(state, "facing", direction.opposite());
            if can_survive(lv, state, pos) {
                return Some(state);
            }
        }
    }
    None
}

/// `TripWireHookBlock.setPlacedBy(level, pos, state, by, stack)`: `calculateState(level, pos, state, false, false, -1, null)`
fn trip_wire_hook_set_placed_by(c: &mut Client, pos: BlockPos, state: u16, _stack: &ItemStack) {
    calculate_state(c, pos, state, false, false, -1, None);
}

/// `TripWireHookBlock.calculateState(level, pos, state, isBeingDestroyed, canUpdate, wireSource, wireSourceState)`.
/// SEAM: the client only runs the level changes. The scheduled tick, `emitState` (sounds and game
/// events) and `notifyNeighbors` (`updateNeighborsAt`, a no-op on the client) are skipped.
fn calculate_state(c: &mut Client, pos: BlockPos, state: u16, is_being_destroyed: bool, can_update: bool, wire_source: i32, wire_source_state: Option<u16>) {
    let t = Table::get(c.v);
    let Some(direction) = t.prop(state, "facing").and_then(dir_by_name) else { return };
    let was_attached = t.get_bool(state, "attached");
    let was_powered = t.get_bool(state, "powered");
    let block = t.block_of(state);
    let mut attached = !is_being_destroyed;
    let mut powered = false;
    let mut receiver_pos: i32 = 0;
    let mut wire_states: [Option<u16>; 42] = [None; 42];

    for i in 1..42 {
        let test_pos = relative_n(pos, direction, i);
        let mut wire_state = state_at(c, test_pos);
        if t.is_block(wire_state, "minecraft:tripwire_hook") {
            if t.get_dir(wire_state, "facing") == direction.opposite() {
                receiver_pos = i;
            }
            break;
        }

        if !t.is_block(wire_state, "minecraft:tripwire") && i != wire_source {
            wire_states[i as usize] = None;
            attached = false;
        } else {
            if i == wire_source {
                wire_state = wire_source_state.unwrap_or(wire_state);
            }
            let wire_armed = !t.get_bool(wire_state, "disarmed");
            let wire_powered = t.get_bool(wire_state, "powered");
            powered |= wire_armed && wire_powered;
            wire_states[i as usize] = Some(wire_state);
            if i == wire_source {
                // level.scheduleTick(pos, block, 10): server only
                attached &= wire_armed;
            }
        }
    }

    attached &= receiver_pos > 1;
    powered &= attached;
    let new_state = t.with_bool(t.with_bool(t.default_state(block), "attached", attached), "powered", powered);
    if receiver_pos > 0 {
        let test_pos = relative_n(pos, direction, receiver_pos);
        let opposite = direction.opposite();
        level::set_block(c, test_pos, t.with_dir(new_state, "facing", opposite), 3);
        // notifyNeighbors(block, level, testPos, opposite): updateNeighborsAt, a no-op on the client
        if !t.is_block(state_at(c, pos), "minecraft:tripwire_hook") {
            on_removed(c, new_state, pos);
            return;
        }
        // emitState(level, testPos, ...): sounds and game events only
    }
    // emitState(level, pos, ...): sounds and game events only
    if !is_being_destroyed {
        level::set_block(c, pos, t.with_dir(new_state, "facing", direction), 3);
        // canUpdate → notifyNeighbors: a no-op on the client
        let _ = can_update;
    }
    if was_attached != attached {
        for i in 1..receiver_pos {
            let test_pos = relative_n(pos, direction, i);
            if let Some(wire_data) = wire_states[i as usize] {
                let test_state = state_at(c, test_pos);
                if t.is_block(test_state, "minecraft:tripwire") || t.is_block(test_state, "minecraft:tripwire_hook") {
                    level::set_block(c, test_pos, t.with_bool(wire_data, "attached", attached), 3);
                }
            }
        }
    }
    let _ = was_powered;
}

/// `TripWireHookBlock.onRemoved(state, level, pos)` (its neighbour notification is a client no-op)
fn on_removed(c: &mut Client, state: u16, pos: BlockPos) {
    let t = Table::get(c.v);
    let attached = t.get_bool(state, "attached");
    let powered = t.get_bool(state, "powered");
    if attached || powered {
        calculate_state(c, pos, state, true, false, -1, None);
    }
}

/// `TripWireHookBlock.getDirectSignal(state, level, pos, direction)`
fn trip_wire_hook_get_direct_signal(lv: &Lv, state: u16, _pos: BlockPos, direction: Direction) -> i32 {
    if !lv.t.get_bool(state, "powered") {
        0
    } else if lv.t.get_dir(state, "facing") == direction {
        15
    } else {
        0
    }
}

/// `TripWireHookBlock.ownSignal(state, level, pos)`: `POWERED ? 15 : 0`
fn trip_wire_hook_own_signal(lv: &Lv, state: u16, _pos: BlockPos) -> i32 {
    if lv.t.get_bool(state, "powered") {
        15
    } else {
        0
    }
}

/// `TripWireBlock.shouldConnectTo(blockState, direction)` for the TripWireBlock `block`:
/// `blockState.is(this.hook) ? FACING == direction.opposite() : blockState.is(this)`
fn trip_wire_should_connect_to(lv: &Lv, block: u32, neighbour: u16, direction: Direction) -> bool {
    let t = lv.t;
    if t.is_block(neighbour, "minecraft:tripwire_hook") {
        t.get_dir(neighbour, "facing") == direction.opposite()
    } else {
        t.block_of(neighbour) == block
    }
}

/// `TripWireBlock.getStateForPlacement(context)`
fn trip_wire_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let pos = ctx.clicked_pos();
    let mut s = t.default_state(block);
    s = t.with_bool(s, "north", trip_wire_should_connect_to(lv, block, lv.get(pos.relative(Direction::North)), Direction::North));
    s = t.with_bool(s, "east", trip_wire_should_connect_to(lv, block, lv.get(pos.relative(Direction::East)), Direction::East));
    s = t.with_bool(s, "south", trip_wire_should_connect_to(lv, block, lv.get(pos.relative(Direction::South)), Direction::South));
    s = t.with_bool(s, "west", trip_wire_should_connect_to(lv, block, lv.get(pos.relative(Direction::West)), Direction::West));
    Some(s)
}

/// `TripWireBlock.updateShape(...)`: horizontal neighbours set their connection property
fn trip_wire_update_shape(lv: &Lv, state: u16, _pos: BlockPos, direction: Direction, _neighbour_pos: BlockPos, neighbour_state: u16) -> u16 {
    if direction.axis().is_horizontal() {
        let block = lv.t.block_of(state);
        lv.t.with_bool(state, dir_name(direction), trip_wire_should_connect_to(lv, block, neighbour_state, direction))
    } else {
        state
    }
}

// ---------------------------------------------------------------------------------------------
// VineBlock / MultifaceBlock
// ---------------------------------------------------------------------------------------------

/// `Direction.Plane.HORIZONTAL` (NORTH, EAST, SOUTH, WEST)
const HORIZONTAL: [Direction; 4] = [Direction::North, Direction::East, Direction::South, Direction::West];

/// `MultifaceBlock.hasFace(state, direction)`: `getValueOrElse(property, false)`
fn multiface_has_face(lv: &Lv, state: u16, direction: Direction) -> bool {
    lv.t.get_bool(state, dir_name(direction))
}

/// `MultifaceBlock.hasAnyFace(state)`
fn multiface_has_any_face(lv: &Lv, state: u16) -> bool {
    Direction::VALUES.iter().any(|&d| multiface_has_face(lv, state, d))
}

/// `MultifaceBlock.hasAnyVacantFace(state)`
fn multiface_has_any_vacant_face(lv: &Lv, state: u16) -> bool {
    Direction::VALUES.iter().any(|&d| !multiface_has_face(lv, state, d))
}

/// `MultifaceBlock.removeFace(state, property)`: AIR when no face is left
fn multiface_remove_face(lv: &Lv, state: u16, direction: Direction) -> u16 {
    let new_state = lv.t.with_bool(state, dir_name(direction), false);
    if multiface_has_any_face(lv, new_state) {
        new_state
    } else {
        lv.t.air
    }
}

/// `MultifaceBlock.canAttachTo(level, direction, neighbourPos, neighbourState)`: the neighbour's
/// support shape or its collision shape is a full face towards this block. `isFaceSupported` is
/// true for every face in this version (nothing overrides it).
fn multiface_can_attach_to(lv: &Lv, direction: Direction, _neighbour_pos: BlockPos, neighbour_state: u16) -> bool {
    let t = lv.t;
    crate::interact::world::multiface_can_attach_to(t, direction, neighbour_state)
}

/// `MultifaceBlock.canAttachTo(level, pos, directionTowardsNeighbour)`
fn multiface_can_attach_at(lv: &Lv, pos: BlockPos, direction: Direction) -> bool {
    let neighbour_pos = pos.relative(direction);
    multiface_can_attach_to(lv, direction, neighbour_pos, lv.get(neighbour_pos))
}

/// `VineBlock.isAcceptableNeighbour(level, neighbourPos, directionToNeighbour)`
fn vine_is_acceptable_neighbour(lv: &Lv, neighbour_pos: BlockPos, direction: Direction) -> bool {
    multiface_can_attach_to(lv, direction, neighbour_pos, lv.get(neighbour_pos))
}

/// `VineBlock.countFaces(state)`: over `PROPERTY_BY_DIRECTION` (every direction but DOWN)
fn vine_count_faces(lv: &Lv, state: u16) -> usize {
    Direction::VALUES.iter().filter(|&&d| d != Direction::Down && lv.t.get_bool(state, dir_name(d))).count()
}

/// `VineBlock.hasFaces(state)`
fn vine_has_faces(lv: &Lv, state: u16) -> bool {
    vine_count_faces(lv, state) > 0
}

/// `VineBlock.canSupportAtFace(level, pos, direction)` for the vine block `block`
fn vine_can_support_at_face(lv: &Lv, block: u32, pos: BlockPos, direction: Direction) -> bool {
    if direction == Direction::Down {
        return false;
    }
    let relative = pos.relative(direction);
    if vine_is_acceptable_neighbour(lv, relative, direction) {
        return true;
    }
    if direction.axis() == Axis::Y {
        return false;
    }
    let above_state = lv.get(pos.above());
    lv.t.block_of(above_state) == block && lv.t.get_bool(above_state, dir_name(direction))
}

/// `VineBlock.getUpdatedState(state, level, pos)` for the vine block `block`
fn vine_get_updated_state(lv: &Lv, block: u32, state: u16, pos: BlockPos) -> u16 {
    let t = lv.t;
    let mut state = state;
    let above_pos = pos.above();
    if t.get_bool(state, "up") {
        state = t.with_bool(state, "up", vine_is_acceptable_neighbour(lv, above_pos, Direction::Down));
    }
    let mut above_state: Option<u16> = None;
    for direction in HORIZONTAL {
        let property = dir_name(direction);
        if t.get_bool(state, property) {
            let mut can_support = vine_can_support_at_face(lv, block, pos, direction);
            if !can_support {
                let a = *above_state.get_or_insert_with(|| lv.get(above_pos));
                can_support = t.block_of(a) == block && t.get_bool(a, property);
            }
            state = t.with_bool(state, property, can_support);
        }
    }
    state
}

/// `VineBlock.canSurvive(state, level, pos)`
fn vine_can_survive(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let block = lv.t.block_of(state);
    vine_has_faces(lv, vine_get_updated_state(lv, block, state, pos))
}

/// `VineBlock.updateShape(...)`: DOWN is the default (unchanged); otherwise the updated state, or AIR without faces
fn vine_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    if direction == Direction::Down {
        return state;
    }
    let block = lv.t.block_of(state);
    let block_state = vine_get_updated_state(lv, block, state, pos);
    if !vine_has_faces(lv, block_state) {
        lv.t.air
    } else {
        block_state
    }
}

/// `VineBlock.canBeReplaced(state, context)`
fn vine_can_be_replaced(lv: &Lv, state: u16, ctx: &PlaceCtx) -> bool {
    let clicked_state = lv.get(ctx.clicked_pos());
    if lv.t.block_of(clicked_state) == lv.t.block_of(state) {
        vine_count_faces(lv, clicked_state) < 5
    } else {
        can_be_replaced_default(lv, state, ctx)
    }
}

/// `VineBlock.getStateForPlacement(context)` for the vine block `block`
fn vine_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let clicked_pos = ctx.clicked_pos();
    let clicked_state = lv.get(clicked_pos);
    let clicked_vine = t.block_of(clicked_state) == block;
    let result = if clicked_vine { clicked_state } else { t.default_state(block) };
    for direction in ctx.nearest_looking_directions() {
        if direction != Direction::Down {
            let face = dir_name(direction);
            let face_occupied = clicked_vine && t.get_bool(clicked_state, face);
            if !face_occupied && vine_can_support_at_face(lv, block, clicked_pos, direction) {
                return Some(t.with_bool(result, face, true));
            }
        }
    }
    if clicked_vine {
        Some(result)
    } else {
        None
    }
}

/// `MultifaceBlock.canSurvive(state, level, pos)`
fn multiface_can_survive(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let mut has_at_least_one_face = false;
    for direction in Direction::VALUES {
        if multiface_has_face(lv, state, direction) {
            if !multiface_can_attach_at(lv, pos, direction) {
                return false;
            }
            has_at_least_one_face = true;
        }
    }
    has_at_least_one_face
}

/// `MultifaceBlock.canBeReplaced(state, context)`: `!itemInHand.is(asItem()) || hasAnyVacantFace(state)`
fn multiface_can_be_replaced(lv: &Lv, state: u16, ctx: &PlaceCtx) -> bool {
    !item_is_block_item(lv.t, &ctx.item, lv.t.block_of(state)) || multiface_has_any_vacant_face(lv, state)
}

/// `MultifaceBlock.isValidStateForPlacement(level, oldState, placementPos, placementDirection)` for the block `block`
fn multiface_is_valid_state_for_placement(lv: &Lv, block: u32, old_state: u16, placement_pos: BlockPos, direction: Direction) -> bool {
    // isFaceSupported is true for every direction of this block
    if lv.t.block_of(old_state) != block || !multiface_has_face(lv, old_state, direction) {
        let neighbour_pos = placement_pos.relative(direction);
        multiface_can_attach_to(lv, direction, neighbour_pos, lv.get(neighbour_pos))
    } else {
        false
    }
}

/// `MultifaceBlock.getStateForPlacement(oldState, level, placementPos, placementDirection)` for the block `block`
fn multiface_get_state_for_placement_dir(lv: &Lv, block: u32, old_state: u16, placement_pos: BlockPos, direction: Direction) -> Option<u16> {
    let t = lv.t;
    if !multiface_is_valid_state_for_placement(lv, block, old_state, placement_pos, direction) {
        return None;
    }
    let new_state = if t.block_of(old_state) == block {
        old_state
    } else if t.fluid_is_water(old_state) && t.fluid(old_state).is_source() {
        // oldState.getFluidState().isSourceOfType(Fluids.WATER)
        t.with_bool(t.default_state(block), "waterlogged", true)
    } else {
        t.default_state(block)
    };
    Some(t.with_bool(new_state, dir_name(direction), true))
}

/// `MultifaceBlock.getStateForPlacement(context)` for the block `block`
fn multiface_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let place_pos = ctx.clicked_pos();
    let old_state = lv.get(place_pos);
    ctx.nearest_looking_directions().into_iter().find_map(|direction| multiface_get_state_for_placement_dir(lv, block, old_state, place_pos, direction))
}

/// `MultifaceBlock.updateShape(...)`
fn multiface_update_shape(lv: &Lv, state: u16, _pos: BlockPos, direction: Direction, neighbour_pos: BlockPos, neighbour_state: u16) -> u16 {
    // ticks.scheduleTick for WATERLOGGED: server only
    if !multiface_has_any_face(lv, state) {
        lv.t.air
    } else if multiface_has_face(lv, state, direction) && !multiface_can_attach_to(lv, direction, neighbour_pos, neighbour_state) {
        multiface_remove_face(lv, state, direction)
    } else {
        state
    }
}

// ---------------------------------------------------------------------------------------------
// AmethystClusterBlock / EndRodBlock / LightningRodBlock / ChainBlock / RotatedPillarBlock
// ---------------------------------------------------------------------------------------------

/// `AmethystClusterBlock.getStateForPlacement(context)`
fn amethyst_cluster_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let s = t.with_bool(t.default_state(block), "waterlogged", lv.fluid_is_water(ctx.clicked_pos()));
    Some(t.with_dir(s, "facing", ctx.clicked_face()))
}

/// `AmethystClusterBlock.canSurvive(state, level, pos)`
fn amethyst_cluster_can_survive(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let direction = lv.t.get_dir(state, "facing");
    let adjacent_pos = pos.relative(direction.opposite());
    lv.face_sturdy(adjacent_pos, direction, SupportType::Full)
}

/// `EndRodBlock.getStateForPlacement(context)`
fn end_rod_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let clicked_face = ctx.clicked_face();
    let block_state = lv.get(ctx.clicked_pos().relative(clicked_face.opposite()));
    if t.block_of(block_state) == block && t.get_dir(block_state, "facing") == clicked_face {
        Some(t.with_dir(t.default_state(block), "facing", clicked_face.opposite()))
    } else {
        Some(t.with_dir(t.default_state(block), "facing", clicked_face))
    }
}

/// `LightningRodBlock.getStateForPlacement(context)`
fn lightning_rod_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let is_water_source = lv.fluid_is_water(ctx.clicked_pos());
    let s = t.with_dir(t.default_state(block), "facing", ctx.clicked_face());
    Some(t.with_bool(s, "waterlogged", is_water_source))
}

/// `LightningRodBlock.getDirectSignal(state, level, pos, direction)`: `POWERED && FACING == direction ? 15 : 0`
fn lightning_rod_get_direct_signal(lv: &Lv, state: u16, _pos: BlockPos, direction: Direction) -> i32 {
    if lv.t.get_bool(state, "powered") && lv.t.get_dir(state, "facing") == direction {
        15
    } else {
        0
    }
}

/// `LightningRodBlock.ownSignal(state, level, pos)`: `POWERED ? 15 : 0`
fn lightning_rod_own_signal(lv: &Lv, state: u16, _pos: BlockPos) -> i32 {
    if lv.t.get_bool(state, "powered") {
        15
    } else {
        0
    }
}

/// `ChainBlock.getStateForPlacement(context)`: `super.getStateForPlacement(context).setValue(WATERLOGGED, isWaterSource)`
fn chain_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let is_water_source = lv.fluid_is_water(ctx.clicked_pos());
    let s = rotated_pillar_get_state_for_placement(lv, block, ctx)?;
    Some(lv.t.with_bool(s, "waterlogged", is_water_source))
}

/// `RotatedPillarBlock.getStateForPlacement(context)`: `defaultBlockState().setValue(AXIS, clickedFace.getAxis())`
fn rotated_pillar_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    Some(t.with(t.default_state(block), "axis", axis_name(ctx.clicked_face().axis())))
}

// ---------------------------------------------------------------------------------------------
// GlowLichenBlock.isValidBonemealTarget: its `MultifaceSpreader` with the default config
// ---------------------------------------------------------------------------------------------

/// `GlowLichenBlock.isValidBonemealTarget(level, pos, state)`: for some face,
/// `spreader.canSpreadInAnyDirection(state, level, pos, face.getOpposite())`.
fn glow_lichen_is_valid_bonemeal_target(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let block = lv.t.block_of(state);
    Direction::VALUES.iter().any(|&face| spreader_can_spread_in_any_direction(lv, block, state, pos, face.opposite()))
}

/// `MultifaceSpreader.canSpreadInAnyDirection(state, level, pos, startingFace)`; `block` is the
/// spreader's own block (`DefaultSpreaderConfig.block`).
fn spreader_can_spread_in_any_direction(lv: &Lv, block: u32, state: u16, pos: BlockPos, starting_face: Direction) -> bool {
    Direction::VALUES.iter().any(|&spread| spreader_from_face_toward_direction(lv, block, state, pos, starting_face, spread))
}

/// `MultifaceSpreader.getSpreadFromFaceTowardDirection(state, level, pos, startingFace,
/// spreadDirection, canSpreadInto)` with the default config (`isOtherBlockValidAsSource` is false):
/// the starting face is set and the spread direction is not, and one spread position of
/// `DEFAULT_SPREAD_ORDER` is accepted.
fn spreader_from_face_toward_direction(lv: &Lv, block: u32, state: u16, pos: BlockPos, from: Direction, spread: Direction) -> bool {
    if spread.axis() == from.axis() {
        return false;
    }
    if !(multiface_has_face(lv, state, from) && !multiface_has_face(lv, state, spread)) {
        return false;
    }
    // SpreadType.getSpreadPos for SAME_POSITION, SAME_PLANE and WRAP_AROUND, as (pos, face)
    let candidates = [
        (pos, spread),
        (pos.relative(spread), from),
        (pos.relative(spread).relative(from), spread.opposite()),
    ];
    candidates.into_iter().any(|(spread_pos, face)| spreader_can_spread_into(lv, block, spread_pos, face))
}

/// `DefaultSpreaderConfig.canSpreadInto(level, sourcePos, spreadPos)`: the existing block can be
/// replaced by the lichen (`stateCanBeReplaced`: air, this block, or a water source) and this block
/// is a valid state there (`MultifaceBlock.isValidStateForPlacement`, in `multiface_is_valid_state_for_placement`).
fn spreader_can_spread_into(lv: &Lv, block: u32, spread_pos: BlockPos, face: Direction) -> bool {
    let t = lv.t;
    let existing = lv.get(spread_pos);
    let can_be_replaced = t.flags(existing).is_air()
        || t.block_of(existing) == block
        || (t.is_block(existing, "minecraft:water") && t.fluid(existing).is_source());
    can_be_replaced && multiface_is_valid_state_for_placement(lv, block, existing, spread_pos, face)
}
