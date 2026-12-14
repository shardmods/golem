//! Batch "connecting" (ported from ref/src/26.2/net/minecraft/world/level/block): FenceBlock FenceGateBlock IronBarsBlock WallBlock TrapDoorBlock RedStoneWireBlock BaseRailBlock DetectorRailBlock BasePressurePlateBlock CarpetBlock MossyCarpetBlock SnowLayerBlock SnowyBlock.

use super::{can_survive, item_is_block_item, BlockClass, Lv, UseHit};
use crate::client::Client;
use crate::interact::level;
use crate::interact::place::PlaceCtx;
use crate::interact::result::IResult;
use crate::interact::world::{dir_name, Table};
use golem::data::{ShapeKind, SupportType};
use golem_math::shapes::{join_is_not_empty, BooleanOp, VoxelShape};
use golem_math::{Axis, BlockPos, Direction};
use golem_proto::item::ItemStack;

pub(super) const CLASSES: &[BlockClass] = &[
    BlockClass {
        name: "FenceBlock",
        get_state_for_placement: Some(fence_get_state_for_placement),
        update_shape: Some(fence_update_shape),
        use_without_item: Some(fence_use_without_item),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "FenceGateBlock",
        get_state_for_placement: Some(fence_gate_get_state_for_placement),
        update_shape: Some(fence_gate_update_shape),
        use_without_item: Some(fence_gate_use_without_item),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "IronBarsBlock",
        get_state_for_placement: Some(iron_bars_get_state_for_placement),
        update_shape: Some(iron_bars_update_shape),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "WallBlock",
        get_state_for_placement: Some(wall_get_state_for_placement),
        update_shape: Some(wall_update_shape),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "TrapDoorBlock",
        get_state_for_placement: Some(trap_door_get_state_for_placement),
        update_shape: Some(trap_door_update_shape),
        use_without_item: Some(trap_door_use_without_item),
        ..BlockClass::EMPTY
    },
    // 26.2 `RedStoneWireBlock`; 26.3 renamed it `RedstoneWireBlock` (same methods, see REDSTONE_WIRE)
    BlockClass { name: "RedStoneWireBlock", ..REDSTONE_WIRE },
    BlockClass { name: "RedstoneWireBlock", ..REDSTONE_WIRE },
    BlockClass {
        name: "BaseRailBlock",
        get_state_for_placement: Some(rail_get_state_for_placement),
        can_survive: Some(rail_can_survive),
        update_shape: Some(rail_update_shape),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "DetectorRailBlock",
        get_direct_signal: Some(detector_rail_get_direct_signal),
        own_signal: Some(detector_rail_own_signal),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "BasePressurePlateBlock",
        can_survive: Some(plate_can_survive),
        update_shape: Some(plate_update_shape),
        get_direct_signal: Some(plate_get_direct_signal),
        own_signal: Some(plate_own_signal),
        ..BlockClass::EMPTY
    },
    BlockClass { name: "CarpetBlock", can_survive: Some(carpet_can_survive), update_shape: Some(carpet_update_shape), ..BlockClass::EMPTY },
    BlockClass {
        name: "MossyCarpetBlock",
        get_state_for_placement: Some(mossy_carpet_get_state_for_placement),
        can_survive: Some(mossy_carpet_can_survive),
        update_shape: Some(mossy_carpet_update_shape),
        set_placed_by: Some(mossy_carpet_set_placed_by),
        is_valid_bonemeal_target: Some(mossy_carpet_is_valid_bonemeal_target),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "SnowLayerBlock",
        get_state_for_placement: Some(snow_layer_get_state_for_placement),
        can_be_replaced: Some(snow_layer_can_be_replaced),
        can_survive: Some(snow_layer_can_survive),
        update_shape: Some(snow_layer_update_shape),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "SnowyBlock",
        get_state_for_placement: Some(snowy_get_state_for_placement),
        update_shape: Some(snowy_update_shape),
        ..BlockClass::EMPTY
    },
];

/// `Direction.Plane.HORIZONTAL` order.
const HORIZONTAL: [Direction; 4] = [Direction::North, Direction::East, Direction::South, Direction::West];

// ---------------------------------------------------------------------------------------------
// Shape helpers (the parts of VoxelShape / Block that these classes use)
// ---------------------------------------------------------------------------------------------

/// `Block.box(...)`: sixteenths of a block.
fn box16(x0: f64, y0: f64, z0: f64, x1: f64, y1: f64, z1: f64) -> VoxelShape {
    VoxelShape::box_shape(x0 / 16.0, y0 / 16.0, z0 / 16.0, x1 / 16.0, y1 / 16.0, z1 / 16.0)
}

use crate::interact::world::{cube_like_along, is_face_full, slice_is_block};

/// `Block.isExceptionForConnection(state)`
fn is_exception_for_connection(lv: &Lv, s: u16) -> bool {
    let t = lv.t;
    t.instance_of(s, "LeavesBlock")
        || t.is_block(s, "minecraft:barrier")
        || t.is_block(s, "minecraft:carved_pumpkin")
        || t.is_block(s, "minecraft:jack_o_lantern")
        || t.is_block(s, "minecraft:melon")
        || t.is_block(s, "minecraft:pumpkin")
        || lv.in_tag(s, "shulker_boxes")
}

/// `isFaceSturdy(level, pos, direction)` (`SupportType.FULL`) of a neighbour state.
fn sturdy(lv: &Lv, s: u16, dir: Direction) -> bool {
    lv.t.face_sturdy(s, dir, SupportType::Full)
}

/// `Block.getBlockSupportShape(state, level, pos)` (the support shape data).
fn support_shape(lv: &Lv, s: u16) -> &'static VoxelShape {
    lv.t.shape(lv.t.d.state_shape_id(s as u32, ShapeKind::Support))
}

/// `FenceGateBlock.connectsToDirection(state, direction)`
fn fence_gate_connects_to_direction(t: &Table, s: u16, dir: Direction) -> bool {
    t.get_dir(s, "facing").axis() == dir.clockwise().axis()
}

/// `AIR.defaultBlockState()`
fn air(lv: &Lv) -> u16 {
    lv.t.air
}

// ---------------------------------------------------------------------------------------------
// FenceBlock, FenceGateBlock, IronBarsBlock, WallBlock: connections to neighbours
// ---------------------------------------------------------------------------------------------

/// `FenceBlock.connectsTo(state, faceSolid, direction)` with `this` = `block`.
fn fence_connects_to(lv: &Lv, block: u32, s: u16, face_solid: bool, dir: Direction) -> bool {
    let t = lv.t;
    // isSameFence: state.is(FENCES) && state.is(WOODEN_FENCES) == this.defaultBlockState().is(WOODEN_FENCES)
    let same_fence = lv.in_tag(s, "fences") && lv.in_tag(s, "wooden_fences") == lv.in_tag(t.default_state(block), "wooden_fences");
    let gate = t.instance_of(s, "FenceGateBlock") && fence_gate_connects_to_direction(t, s, dir);
    (!is_exception_for_connection(lv, s) && face_solid) || same_fence || gate
}

/// `IronBarsBlock.attachsTo(state, faceSolid)`
fn iron_bars_attaches_to(lv: &Lv, s: u16, face_solid: bool) -> bool {
    (!is_exception_for_connection(lv, s) && face_solid) || lv.t.instance_of(s, "IronBarsBlock") || lv.in_tag(s, "walls")
}

/// `WallBlock.connectsTo(state, faceSolid, direction)`
fn wall_connects_to(lv: &Lv, s: u16, face_solid: bool, dir: Direction) -> bool {
    let t = lv.t;
    lv.in_tag(s, "walls")
        || (!is_exception_for_connection(lv, s) && face_solid)
        || t.instance_of(s, "IronBarsBlock")
        || (t.instance_of(s, "FenceGateBlock") && fence_gate_connects_to_direction(t, s, dir))
}

/// The four horizontal sides of a placed or updated cross-collision block, from the neighbours.
fn cross_sides(lv: &Lv, pos: BlockPos, connects: impl Fn(u16, bool, Direction) -> bool) -> [bool; 4] {
    let mut sides = [false; 4];
    for (i, d) in HORIZONTAL.into_iter().enumerate() {
        let np = pos.relative(d);
        let ns = lv.get(np);
        let opp = d.opposite();
        sides[i] = connects(ns, sturdy(lv, ns, opp), opp);
    }
    sides
}

// ---------------------------------------------------------------------------------------------
// FenceBlock
// ---------------------------------------------------------------------------------------------

/// `FenceBlock.getStateForPlacement(context)`
fn fence_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let pos = ctx.clicked_pos();
    let sides = cross_sides(lv, pos, |s, face, d| fence_connects_to(lv, block, s, face, d));
    let mut s = t.default_state(block);
    for (i, d) in HORIZONTAL.into_iter().enumerate() {
        s = t.with_bool(s, dir_name(d), sides[i]);
    }
    Some(t.with_bool(s, "waterlogged", lv.fluid_is_water(pos)))
}

/// `FenceBlock.updateShape(...)`: the water tick is server-only; horizontal neighbours update
/// their connection, vertical ones keep the state.
fn fence_update_shape(lv: &Lv, state: u16, _pos: BlockPos, direction: Direction, neighbour_pos: BlockPos, neighbour_state: u16) -> u16 {
    let _ = neighbour_pos;
    if !direction.axis().is_horizontal() {
        return state;
    }
    let opp = direction.opposite();
    let block = lv.t.block_of(state);
    let v = fence_connects_to(lv, block, neighbour_state, sturdy(lv, neighbour_state, opp), opp);
    lv.t.with_bool(state, dir_name(direction), v)
}

/// `FenceBlock.useWithoutItem(...)`: `!level.isClientSide() ? LeadItem.bindPlayerMobs : PASS`
fn fence_use_without_item(_c: &mut Client, _state: u16, _hit: &UseHit) -> IResult {
    IResult::Pass
}

// ---------------------------------------------------------------------------------------------
// FenceGateBlock
// ---------------------------------------------------------------------------------------------

/// `FenceGateBlock.isWall(state)`
fn fence_gate_is_wall(lv: &Lv, s: u16) -> bool {
    lv.in_tag(s, "walls")
}

/// `FenceGateBlock.getStateForPlacement(context)`
fn fence_gate_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let pos = ctx.clicked_pos();
    let is_open = lv.has_neighbor_signal(pos);
    let direction = ctx.horizontal_direction();
    let axis = direction.axis();
    let in_wall = (axis == Axis::Z && (fence_gate_is_wall(lv, lv.get(pos.relative(Direction::West))) || fence_gate_is_wall(lv, lv.get(pos.relative(Direction::East)))))
        || (axis == Axis::X && (fence_gate_is_wall(lv, lv.get(pos.relative(Direction::North))) || fence_gate_is_wall(lv, lv.get(pos.relative(Direction::South)))));
    let t = lv.t;
    let s = t.with_dir(t.default_state(block), "facing", direction);
    let s = t.with_bool(s, "open", is_open);
    let s = t.with_bool(s, "powered", is_open);
    Some(t.with_bool(s, "in_wall", in_wall))
}

/// `FenceGateBlock.updateShape(...)`
fn fence_gate_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, _neighbour_pos: BlockPos, neighbour_state: u16) -> u16 {
    let t = lv.t;
    let axis = direction.axis();
    if t.get_dir(state, "facing").clockwise().axis() != axis {
        return state;
    }
    let in_wall = fence_gate_is_wall(lv, neighbour_state) || fence_gate_is_wall(lv, lv.get(pos.relative(direction.opposite())));
    t.with_bool(state, "in_wall", in_wall)
}

/// `FenceGateBlock.useWithoutItem(...)`: toggles `open` on the client, then SUCCESS.
fn fence_gate_use_without_item(c: &mut Client, state: u16, hit: &UseHit) -> IResult {
    let new_state = {
        let Some(lv) = Lv::new(c) else { return IResult::Pass };
        let t = lv.t;
        if t.get_bool(state, "open") {
            t.with_bool(state, "open", false)
        } else {
            let mut s = state;
            // player.getDirection() = Direction.fromYRot(getYRot())
            let direction = Direction::from_y_rot(lv.player.get_y_rot() as f64);
            if t.get_dir(s, "facing") == direction.opposite() {
                s = t.with_dir(s, "facing", direction);
            }
            t.with_bool(s, "open", true)
        }
    };
    level::set_block(c, hit.pos, new_state, 10);
    IResult::SUCCESS
}

// ---------------------------------------------------------------------------------------------
// IronBarsBlock
// ---------------------------------------------------------------------------------------------

/// `IronBarsBlock.getStateForPlacement(context)`
fn iron_bars_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let pos = ctx.clicked_pos();
    let sides = cross_sides(lv, pos, |s, face, _| iron_bars_attaches_to(lv, s, face));
    let mut s = t.default_state(block);
    for (i, d) in HORIZONTAL.into_iter().enumerate() {
        s = t.with_bool(s, dir_name(d), sides[i]);
    }
    Some(t.with_bool(s, "waterlogged", lv.fluid_is_water(pos)))
}

/// `IronBarsBlock.updateShape(...)`
fn iron_bars_update_shape(lv: &Lv, state: u16, _pos: BlockPos, direction: Direction, _neighbour_pos: BlockPos, neighbour_state: u16) -> u16 {
    if !direction.axis().is_horizontal() {
        return state;
    }
    let opp = direction.opposite();
    let v = iron_bars_attaches_to(lv, neighbour_state, sturdy(lv, neighbour_state, opp));
    lv.t.with_bool(state, dir_name(direction), v)
}

// ---------------------------------------------------------------------------------------------
// WallBlock
// ---------------------------------------------------------------------------------------------

/// `WallBlock.TEST_SHAPES_WALL.get(direction)`: `Shapes.rotateHorizontal(Block.boxZ(2, 16, 0, 9))`.
fn wall_test_shape(dir: Direction) -> VoxelShape {
    match dir {
        Direction::North => box16(7.0, 0.0, 0.0, 9.0, 16.0, 9.0),
        Direction::East => box16(7.0, 0.0, 7.0, 16.0, 16.0, 9.0),
        Direction::South => box16(7.0, 0.0, 7.0, 9.0, 16.0, 16.0),
        _ => box16(0.0, 0.0, 7.0, 9.0, 16.0, 9.0),
    }
}

/// `WallBlock.TEST_SHAPE_POST = Block.column(2, 0, 16)`
fn wall_post_test_shape() -> VoxelShape {
    box16(7.0, 0.0, 7.0, 9.0, 16.0, 9.0)
}

/// `WallBlock.isCovered(aboveShape, testShape)` with `aboveShape = top.getCollisionShape().getFaceShape(DOWN)`:
/// `!joinIsNotEmpty(test, aboveShape, ONLY_FIRST)`. The face is the shape itself when cube-like
/// along Y, `Shapes.block()` when the bottom slice is full, else a slice that stops short of
/// y = 1 and so cannot contain a test box spanning [0, 1] in y.
fn wall_is_covered(top: &VoxelShape, test: &VoxelShape) -> bool {
    if top.is_empty() {
        return false;
    }
    if cube_like_along(top, Axis::Y) {
        !join_is_not_empty(test.view(), top.view(), BooleanOp::OnlyFirst)
    } else {
        slice_is_block(top, Axis::Y, false)
    }
}

/// `WallBlock.shouldRaisePost(state, topNeighbour, aboveShape)`
fn wall_should_raise_post(lv: &Lv, s: u16, top_state: u16, top: &VoxelShape) -> bool {
    let t = lv.t;
    if t.instance_of(top_state, "WallBlock") && t.get_bool(top_state, "up") {
        return true;
    }
    let n = t.prop(s, "north").unwrap_or("none");
    let e = t.prop(s, "east").unwrap_or("none");
    let so = t.prop(s, "south").unwrap_or("none");
    let w = t.prop(s, "west").unwrap_or("none");
    let (n_none, s_none, e_none, w_none) = (n == "none", so == "none", e == "none", w == "none");
    let has_corner = (n_none && s_none && w_none && e_none) || n_none != s_none || w_none != e_none;
    if has_corner {
        return true;
    }
    let has_high_wall = (n == "tall" && so == "tall") || (e == "tall" && w == "tall");
    if has_high_wall {
        false
    } else {
        lv.in_tag(top_state, "wall_post_override") || wall_is_covered(top, &wall_post_test_shape())
    }
}

/// `WallBlock.updateShape(level, state, topPos, topNeighbour, north, east, south, west)`
fn wall_shape_from_sides(lv: &Lv, state: u16, top_state: u16, sides: [bool; 4]) -> u16 {
    let t = lv.t;
    let top = t.collision(top_state);
    let mut s = state;
    for (i, d) in HORIZONTAL.into_iter().enumerate() {
        // makeWallState
        let v = if !sides[i] {
            "none"
        } else if wall_is_covered(top, &wall_test_shape(d)) {
            "tall"
        } else {
            "low"
        };
        s = t.with(s, dir_name(d), v);
    }
    let up = wall_should_raise_post(lv, s, top_state, top);
    t.with_bool(s, "up", up)
}

/// `WallBlock.getStateForPlacement(context)`
fn wall_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let pos = ctx.clicked_pos();
    let sides = cross_sides(lv, pos, |s, face, d| wall_connects_to(lv, s, face, d));
    let state = t.with_bool(t.default_state(block), "waterlogged", lv.fluid_is_water(pos));
    let top_state = lv.get(pos.above());
    Some(wall_shape_from_sides(lv, state, top_state, sides))
}

/// `WallBlock.updateShape(...)`: DOWN keeps the state, UP is `topUpdate`, the sides are `sideUpdate`.
fn wall_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, neighbour_pos: BlockPos, neighbour_state: u16) -> u16 {
    let t = lv.t;
    if direction == Direction::Down {
        return state;
    }
    let connected = |d: Direction| t.prop(state, dir_name(d)).is_some_and(|v| v != "none");
    if direction == Direction::Up {
        // topUpdate: the sides keep their connections
        let sides = [connected(Direction::North), connected(Direction::East), connected(Direction::South), connected(Direction::West)];
        return wall_shape_from_sides(lv, state, neighbour_state, sides);
    }
    // sideUpdate
    let opp = direction.opposite();
    let mut sides = [false; 4];
    for (i, d) in HORIZONTAL.into_iter().enumerate() {
        sides[i] = if d == direction {
            wall_connects_to(lv, neighbour_state, sturdy(lv, neighbour_state, opp), opp)
        } else {
            connected(d)
        };
    }
    let _ = neighbour_pos;
    let above = pos.above();
    wall_shape_from_sides(lv, state, lv.get(above), sides)
}

// ---------------------------------------------------------------------------------------------
// TrapDoorBlock
// ---------------------------------------------------------------------------------------------

/// `TrapDoorBlock.getStateForPlacement(context)`
fn trap_door_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let pos = ctx.clicked_pos();
    let mut state = t.default_state(block);
    let replaced_water = lv.fluid_is_water(pos);
    let clicked_face = ctx.clicked_face();
    if !ctx.replacing_clicked_on_block() && clicked_face.axis().is_horizontal() {
        state = t.with_dir(state, "facing", clicked_face);
        let top = ctx.click_location().y - pos.y as f64 > 0.5;
        state = t.with(state, "half", if top { "top" } else { "bottom" });
    } else {
        state = t.with_dir(state, "facing", ctx.horizontal_direction().opposite());
        state = t.with(state, "half", if clicked_face == Direction::Up { "bottom" } else { "top" });
    }
    if lv.has_neighbor_signal(pos) {
        state = t.with_bool(state, "open", true);
        state = t.with_bool(state, "powered", true);
    }
    Some(t.with_bool(state, "waterlogged", replaced_water))
}

/// `TrapDoorBlock.updateShape(...)`: only the server's water tick, then the unchanged state.
fn trap_door_update_shape(_lv: &Lv, state: u16, _pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    state
}

/// `TrapDoorBlock.useWithoutItem(...)`: `type.canOpenByHand()` is false only for IRON
/// (the other trapdoor set types, OAK..BAMBOO, COPPER, CRIMSON, WARPED, are true); then `toggle`.
fn trap_door_use_without_item(c: &mut Client, state: u16, hit: &UseHit) -> IResult {
    let updated = {
        let Some(lv) = Lv::new(c) else { return IResult::Pass };
        if lv.t.is_block(state, "minecraft:iron_trapdoor") {
            return IResult::Pass;
        }
        lv.t.cycle(state, "open")
    };
    level::set_block(c, hit.pos, updated, 2);
    IResult::SUCCESS
}

// ---------------------------------------------------------------------------------------------
// RedStoneWireBlock
//
// The 26.3 `RedstoneWireBlock` declares the same methods as the 26.2 class (getStateForPlacement,
// canSurvive, updateShape, useWithoutItem, getSignal/getDirectSignal/ownSignal). Its only other
// change is a refactor: `shouldConnectTo(state, level, pos, direction)` now calls the virtual
// `state.shouldRedstoneWireConnectTo(level, pos, direction)`, whose overrides (wire: true,
// repeater: facing axis, observer: facing, default: isSignalSource && direction != null) give the
// same answer as 26.2's `shouldConnectTo(state, direction)` for every state.
const REDSTONE_WIRE: BlockClass = BlockClass {
    name: "RedStoneWireBlock",
    get_state_for_placement: Some(redstone_get_state_for_placement),
    can_survive: Some(redstone_can_survive),
    update_shape: Some(redstone_update_shape),
    use_without_item: Some(redstone_use_without_item),
    get_signal: Some(redstone_get_signal),
    get_direct_signal: Some(redstone_get_direct_signal),
    own_signal: Some(redstone_own_signal),
    ..BlockClass::EMPTY
};
// ---------------------------------------------------------------------------------------------

/// `RedstoneSide.isConnected()`
fn rs_connected(v: Option<&str>) -> bool {
    v.is_some_and(|v| v != "none")
}

/// `RedStoneWireBlock.isDot(state)`
fn rs_is_dot(t: &Table, s: u16) -> bool {
    [Direction::North, Direction::East, Direction::South, Direction::West].into_iter().all(|d| !rs_connected(t.prop(s, dir_name(d))))
}

/// `RedStoneWireBlock.isCross(state)`
fn rs_is_cross(t: &Table, s: u16) -> bool {
    [Direction::North, Direction::East, Direction::South, Direction::West].into_iter().all(|d| rs_connected(t.prop(s, dir_name(d))))
}

/// `RedStoneWireBlock.crossState` (the block's default state with all four sides `side`).
fn rs_cross_state(lv: &Lv, block: u32) -> u16 {
    let t = lv.t;
    let mut s = t.default_state(block);
    for d in HORIZONTAL {
        s = t.with(s, dir_name(d), "side");
    }
    s
}

/// `RedStoneWireBlock.shouldConnectTo(blockState, direction)`; `direction` None = the one-argument overload.
fn rs_should_connect_to(lv: &Lv, s: u16, direction: Option<Direction>) -> bool {
    let t = lv.t;
    if t.is_block(s, "minecraft:redstone_wire") {
        true
    } else if t.is_block(s, "minecraft:repeater") {
        let rd = t.get_dir(s, "facing");
        direction == Some(rd) || direction == Some(rd.opposite())
    } else if t.is_block(s, "minecraft:observer") {
        direction.is_some() && direction == Some(t.get_dir(s, "facing"))
    } else {
        t.flags(s).is_signal_source() && direction.is_some()
    }
}

/// `RedStoneWireBlock.canSurviveOn(level, pos, state)`
fn rs_can_survive_on(lv: &Lv, s: u16) -> bool {
    lv.t.face_sturdy(s, Direction::Up, SupportType::Full) || lv.t.is_block(s, "minecraft:hopper")
}

/// `RedStoneWireBlock.getConnectingSide(level, pos, direction, canConnectUp)`; `RedstoneSide` as its serialized name.
fn rs_connecting_side(lv: &Lv, pos: BlockPos, direction: Direction, can_connect_up: bool) -> &'static str {
    let t = lv.t;
    let rel = pos.relative(direction);
    let rel_state = lv.get(rel);
    if can_connect_up {
        let is_placeable_above = t.instance_of(rel_state, "TrapDoorBlock") || rs_can_survive_on(lv, rel_state);
        if is_placeable_above && rs_should_connect_to(lv, lv.get(rel.above()), None) {
            return if t.face_sturdy(rel_state, direction.opposite(), SupportType::Full) { "up" } else { "side" };
        }
    }
    if !rs_should_connect_to(lv, rel_state, Some(direction))
        && (t.flags(rel_state).is_redstone_conductor() || !rs_should_connect_to(lv, lv.get(rel.below()), None))
    {
        "none"
    } else {
        "side"
    }
}

/// `RedStoneWireBlock.getConnectingSide(level, pos, direction)`
fn rs_connecting_side_3(lv: &Lv, pos: BlockPos, direction: Direction) -> &'static str {
    let can_up = !lv.t.flags(lv.get(pos.above())).is_redstone_conductor();
    rs_connecting_side(lv, pos, direction, can_up)
}

/// `RedStoneWireBlock.getMissingConnections(level, state, pos)`
fn rs_missing_connections(lv: &Lv, mut state: u16, pos: BlockPos) -> u16 {
    let t = lv.t;
    let can_up = !t.flags(lv.get(pos.above())).is_redstone_conductor();
    for d in HORIZONTAL {
        if !rs_connected(t.prop(state, dir_name(d))) {
            let side = rs_connecting_side(lv, pos, d, can_up);
            state = t.with(state, dir_name(d), side);
        }
    }
    state
}

/// `RedStoneWireBlock.getConnectionState(level, state, pos)` with `this` = `block`.
fn rs_connection_state(lv: &Lv, block: u32, state: u16, pos: BlockPos) -> u16 {
    let t = lv.t;
    let was_dot = rs_is_dot(t, state);
    let base = t.with_int(t.default_state(block), "power", t.get_int(state, "power"));
    let mut s = rs_missing_connections(lv, base, pos);
    if was_dot && rs_is_dot(t, s) {
        return s;
    }
    let north = rs_connected(t.prop(s, "north"));
    let south = rs_connected(t.prop(s, "south"));
    let east = rs_connected(t.prop(s, "east"));
    let west = rs_connected(t.prop(s, "west"));
    let ns_empty = !north && !south;
    let ew_empty = !east && !west;
    if !west && ns_empty {
        s = t.with(s, "west", "side");
    }
    if !east && ns_empty {
        s = t.with(s, "east", "side");
    }
    if !north && ew_empty {
        s = t.with(s, "north", "side");
    }
    if !south && ew_empty {
        s = t.with(s, "south", "side");
    }
    s
}

/// `RedStoneWireBlock.getStateForPlacement(context)`
fn redstone_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    Some(rs_connection_state(lv, block, rs_cross_state(lv, block), ctx.clicked_pos()))
}

/// `RedStoneWireBlock.canSurvive(state, level, pos)`
fn redstone_can_survive(lv: &Lv, _state: u16, pos: BlockPos) -> bool {
    let below = pos.below();
    rs_can_survive_on(lv, lv.get(below))
}

/// `RedStoneWireBlock.updateShape(...)`
fn redstone_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, neighbour_pos: BlockPos, neighbour_state: u16) -> u16 {
    let t = lv.t;
    let block = t.block_of(state);
    if direction == Direction::Down {
        return if !rs_can_survive_on(lv, neighbour_state) { air(lv) } else { state };
    }
    let _ = neighbour_pos;
    if direction == Direction::Up {
        return rs_connection_state(lv, block, state, pos);
    }
    let side = rs_connecting_side_3(lv, pos, direction);
    let prop = dir_name(direction);
    let side_connected = side != "none";
    if side_connected == rs_connected(t.prop(state, prop)) && !rs_is_cross(t, state) {
        t.with(state, prop, side)
    } else {
        let base = t.with_int(rs_cross_state(lv, block), "power", t.get_int(state, "power"));
        rs_connection_state(lv, block, t.with(base, prop, side), pos)
    }
}

/// `RedStoneWireBlock.useWithoutItem(...)`. The client's `updatesOnShapeChange` reaches
/// `Level.updateNeighborsAtExceptFromFacing`, which is empty on the client.
fn redstone_use_without_item(c: &mut Client, state: u16, hit: &UseHit) -> IResult {
    let new_state = {
        let Some(lv) = Lv::new(c) else { return IResult::Pass };
        let t = lv.t;
        if !lv.may_build() {
            return IResult::Pass;
        }
        if !(rs_is_cross(t, state) || rs_is_dot(t, state)) {
            return IResult::Pass;
        }
        let block = t.block_of(state);
        let base = if rs_is_cross(t, state) { t.default_state(block) } else { rs_cross_state(&lv, block) };
        let base = t.with_int(base, "power", t.get_int(state, "power"));
        let ns = rs_connection_state(&lv, block, base, hit.pos);
        if ns == state {
            return IResult::Pass;
        }
        ns
    };
    level::set_block(c, hit.pos, new_state, 3);
    IResult::SUCCESS
}

/// `RedStoneWireBlock.getSignal(state, level, pos, direction)`; `shouldSignal` is only cleared by
/// `getBlockSignal` (server evaluator), so it is true on the client.
fn redstone_get_signal(lv: &Lv, state: u16, pos: BlockPos, direction: Direction) -> i32 {
    if direction == Direction::Down {
        return 0;
    }
    let power = redstone_own_signal(lv, state, pos);
    if power == 0 {
        return 0;
    }
    if direction != Direction::Up {
        let conn = rs_connection_state(lv, lv.t.block_of(state), state, pos);
        if !rs_connected(lv.t.prop(conn, dir_name(direction.opposite()))) {
            return 0;
        }
    }
    power
}

/// `RedStoneWireBlock.getDirectSignal(state, level, pos, direction)`: `state.getSignal(...)`.
fn redstone_get_direct_signal(lv: &Lv, state: u16, pos: BlockPos, direction: Direction) -> i32 {
    lv.state_signal(state, pos, direction)
}

/// `RedStoneWireBlock.ownSignal(state, level, pos)`
fn redstone_own_signal(lv: &Lv, state: u16, _pos: BlockPos) -> i32 {
    lv.t.get_int(state, "power")
}

// ---------------------------------------------------------------------------------------------
// BaseRailBlock, DetectorRailBlock
// ---------------------------------------------------------------------------------------------

/// `BaseRailBlock.getStateForPlacement(context)`; the `shape` property is "shape" on every rail.
fn rail_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let is_water_source = lv.fluid_is_water(ctx.clicked_pos());
    let direction = ctx.horizontal_direction();
    let east_west = direction == Direction::East || direction == Direction::West;
    let s = t.with(t.default_state(block), "shape", if east_west { "east_west" } else { "north_south" });
    Some(t.with_bool(s, "waterlogged", is_water_source))
}

/// `BaseRailBlock.canSurvive(state, level, pos)`
fn rail_can_survive(lv: &Lv, _state: u16, pos: BlockPos) -> bool {
    lv.can_support_rigid_block(pos.below())
}

/// `BaseRailBlock.updateShape(...)`: the server's water tick, then the unchanged state.
fn rail_update_shape(_lv: &Lv, state: u16, _pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    state
}

/// `DetectorRailBlock.getDirectSignal(state, level, pos, direction)`
fn detector_rail_get_direct_signal(lv: &Lv, state: u16, _pos: BlockPos, direction: Direction) -> i32 {
    if !lv.t.get_bool(state, "powered") {
        0
    } else if direction == Direction::Up {
        15
    } else {
        0
    }
}

/// `DetectorRailBlock.ownSignal(state, level, pos)`
fn detector_rail_own_signal(lv: &Lv, state: u16, _pos: BlockPos) -> i32 {
    if lv.t.get_bool(state, "powered") {
        15
    } else {
        0
    }
}

// ---------------------------------------------------------------------------------------------
// BasePressurePlateBlock
// ---------------------------------------------------------------------------------------------

/// `BasePressurePlateBlock.canSurvive(state, level, pos)`
fn plate_can_survive(lv: &Lv, _state: u16, pos: BlockPos) -> bool {
    let below = pos.below();
    lv.can_support_rigid_block(below) || lv.can_support_center(below, Direction::Up)
}

/// `BasePressurePlateBlock.updateShape(...)`: a DOWN neighbour that no longer supports the plate
/// removes it; otherwise the state is unchanged.
fn plate_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    if direction == Direction::Down && !can_survive(lv, state, pos) {
        air(lv)
    } else {
        state
    }
}

/// `BasePressurePlateBlock.getSignalForState(state)` for its subclasses:
/// `WeightedPressurePlateBlock` returns POWER, `PressurePlateBlock` returns 15 when POWERED.
fn plate_signal_for_state(lv: &Lv, state: u16) -> i32 {
    if lv.t.instance_of(state, "WeightedPressurePlateBlock") {
        lv.t.get_int(state, "power")
    } else if lv.t.get_bool(state, "powered") {
        15
    } else {
        0
    }
}

/// `BasePressurePlateBlock.getDirectSignal(state, level, pos, direction)`
fn plate_get_direct_signal(lv: &Lv, state: u16, _pos: BlockPos, direction: Direction) -> i32 {
    if direction == Direction::Up {
        plate_signal_for_state(lv, state)
    } else {
        0
    }
}

/// `BasePressurePlateBlock.ownSignal(state, level, pos)`
fn plate_own_signal(lv: &Lv, state: u16, _pos: BlockPos) -> i32 {
    plate_signal_for_state(lv, state)
}

// ---------------------------------------------------------------------------------------------
// CarpetBlock, MossyCarpetBlock
// ---------------------------------------------------------------------------------------------

/// `CarpetBlock.canSurvive(state, level, pos)`: `!level.isEmptyBlock(pos.below())`
fn carpet_can_survive(lv: &Lv, _state: u16, pos: BlockPos) -> bool {
    !lv.t.is_air(lv.get(pos.below()))
}

/// `CarpetBlock.updateShape(...)`
fn carpet_update_shape(lv: &Lv, state: u16, pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    if !can_survive(lv, state, pos) {
        air(lv)
    } else {
        state
    }
}

/// `MultifaceBlock.canAttachTo(level, pos, direction)`
fn multiface_can_attach_to(lv: &Lv, pos: BlockPos, dir: Direction) -> bool {
    let np = pos.relative(dir);
    let ns = lv.get(np);
    is_face_full(support_shape(lv, ns), dir.opposite()) || is_face_full(lv.t.collision(ns), dir.opposite())
}

/// `MossyCarpetBlock.canSupportAtFace(level, pos, direction)`
fn mossy_can_support_at_face(lv: &Lv, pos: BlockPos, dir: Direction) -> bool {
    dir != Direction::Up && multiface_can_attach_to(lv, pos, dir)
}

/// `MossyCarpetBlock.getUpdatedState(state, level, pos, createSides)`
fn mossy_get_updated_state(lv: &Lv, mut state: u16, pos: BlockPos, create_sides: bool) -> u16 {
    let t = lv.t;
    let mut above_state: Option<u16> = None;
    let mut below_state: Option<u16> = None;
    let create_sides = create_sides || t.get_bool(state, "bottom");
    for d in HORIZONTAL {
        let prop = dir_name(d);
        let mut side = if mossy_can_support_at_face(lv, pos, d) {
            if create_sides {
                "low"
            } else {
                t.prop(state, prop).unwrap_or("none")
            }
        } else {
            "none"
        };
        if side == "low" {
            let above = *above_state.get_or_insert_with(|| lv.get(pos.above()));
            if t.is_block(above, "minecraft:pale_moss_carpet") && t.prop(above, prop).is_some_and(|v| v != "none") && !t.get_bool(above, "bottom") {
                side = "tall";
            }
            if !t.get_bool(state, "bottom") {
                let below = *below_state.get_or_insert_with(|| lv.get(pos.below()));
                if t.is_block(below, "minecraft:pale_moss_carpet") && t.prop(below, prop) == Some("none") {
                    side = "none";
                }
            }
        }
        state = t.with(state, prop, side);
    }
    state
}

/// `MossyCarpetBlock.hasFaces(state)`
fn mossy_has_faces(lv: &Lv, s: u16) -> bool {
    let t = lv.t;
    if t.get_bool(s, "bottom") {
        return true;
    }
    HORIZONTAL.into_iter().any(|d| t.prop(s, dir_name(d)).is_some_and(|v| v != "none"))
}

/// `MossyCarpetBlock.getStateForPlacement(context)`
fn mossy_carpet_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    Some(mossy_get_updated_state(lv, lv.t.default_state(block), ctx.clicked_pos(), true))
}

/// `MossyCarpetBlock.canSurvive(state, level, pos)`
fn mossy_carpet_can_survive(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let t = lv.t;
    let below = lv.get(pos.below());
    if t.get_bool(state, "bottom") {
        !t.is_air(below)
    } else {
        t.same_block(below, state) && t.get_bool(below, "bottom")
    }
}

/// `MossyCarpetBlock.updateShape(...)`
fn mossy_carpet_update_shape(lv: &Lv, state: u16, pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    if !can_survive(lv, state, pos) {
        return air(lv);
    }
    let updated = mossy_get_updated_state(lv, state, pos, false);
    if !mossy_has_faces(lv, updated) {
        air(lv)
    } else {
        updated
    }
}

/// `MossyCarpetBlock.setPlacedBy(...)`: the topper is placed only `if (!level.isClientSide())`.
fn mossy_carpet_set_placed_by(_c: &mut Client, _pos: BlockPos, _state: u16, _stack: &ItemStack) {}

/// `MossyCarpetBlock.createTopperWithSideChance(level, pos, sideSurvivalTest)` with `() -> true`:
/// the pale moss carpet that would grow above `pos`, or None for AIR. The side test always passes,
/// so no side is cleared.
fn mossy_create_topper(lv: &Lv, pos: BlockPos) -> Option<u16> {
    let t = lv.t;
    let above = pos.above();
    let above_previous = lv.get(above);
    let is_mossy_carpet_above = t.is_block(above_previous, "minecraft:pale_moss_carpet");
    if (!is_mossy_carpet_above || !t.get_bool(above_previous, "bottom")) && (is_mossy_carpet_above || t.flags(above_previous).is_replaceable()) {
        let no_carpet_base = t.with_bool(t.default_of("minecraft:pale_moss_carpet"), "bottom", false);
        let above_state = mossy_get_updated_state(lv, no_carpet_base, above, true);
        if mossy_has_faces(lv, above_state) && above_state != above_previous {
            Some(above_state)
        } else {
            None
        }
    } else {
        None
    }
}

/// `MossyCarpetBlock.isValidBonemealTarget(level, pos, state)`: `state.getValue(BASE) && !createTopperWithSideChance(level, pos, () -> true).isAir()`.
fn mossy_carpet_is_valid_bonemeal_target(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    lv.t.get_bool(state, "bottom") && mossy_create_topper(lv, pos).is_some()
}

// ---------------------------------------------------------------------------------------------
// SnowLayerBlock
// ---------------------------------------------------------------------------------------------

/// `SnowLayerBlock.canBeReplaced(state, context)`
fn snow_layer_can_be_replaced(lv: &Lv, state: u16, ctx: &PlaceCtx) -> bool {
    let t = lv.t;
    let layers = t.get_int(state, "layers");
    if !item_is_block_item(t, &ctx.item, t.block_of(state)) || layers >= 8 {
        layers == 1
    } else if ctx.replacing_clicked_on_block() {
        ctx.clicked_face() == Direction::Up
    } else {
        true
    }
}

/// `SnowLayerBlock.getStateForPlacement(context)`
fn snow_layer_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let s = lv.get(ctx.clicked_pos());
    if t.block_of(s) == block {
        let layers = t.get_int(s, "layers");
        Some(t.with_int(s, "layers", (layers + 1).min(8)))
    } else {
        Some(t.default_state(block))
    }
}

/// `SnowLayerBlock.canSurvive(state, level, pos)`
fn snow_layer_can_survive(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let t = lv.t;
    let below = pos.below();
    let below_state = lv.get(below);
    if lv.in_tag(below_state, "cannot_support_snow_layer") {
        false
    } else if lv.in_tag(below_state, "support_override_snow_layer") {
        true
    } else {
        is_face_full(t.collision(below_state), Direction::Up) || (t.same_block(below_state, state) && t.get_int(below_state, "layers") == 8)
    }
}

/// `SnowLayerBlock.updateShape(...)`
fn snow_layer_update_shape(lv: &Lv, state: u16, pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    if !can_survive(lv, state, pos) {
        air(lv)
    } else {
        state
    }
}

// ---------------------------------------------------------------------------------------------
// SnowyBlock
// ---------------------------------------------------------------------------------------------

/// `SnowyBlock.isSnowySetting(aboveState)`: `aboveState.is(BlockTags.SNOW)`
fn snowy_is_snowy_setting(lv: &Lv, s: u16) -> bool {
    lv.in_tag(s, "snow")
}

/// `SnowyBlock.getStateForPlacement(context)`
fn snowy_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let above = lv.get(ctx.clicked_pos().above());
    Some(lv.t.with_bool(lv.t.default_state(block), "snowy", snowy_is_snowy_setting(lv, above)))
}

/// `SnowyBlock.updateShape(...)`: only the UP neighbour changes SNOWY.
fn snowy_update_shape(lv: &Lv, state: u16, _pos: BlockPos, direction: Direction, _neighbour_pos: BlockPos, neighbour_state: u16) -> u16 {
    if direction == Direction::Up {
        lv.t.with_bool(state, "snowy", snowy_is_snowy_setting(lv, neighbour_state))
    } else {
        state
    }
}
