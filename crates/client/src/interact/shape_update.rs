//! `BlockState.updateNeighbourShapes` / `updateShape`: what a client-side block change does to
//! the blocks around it (fence, wall and pane connections, stairs shapes, double plants, ...).
//!
//! On the client `Block.updateOrDestroy` never removes a block (a neighbour whose `updateShape`
//! answers air stays until the server says so); it only applies non-air replacements.

use super::world::Table;
use crate::client::Client;
use golem_math::{BlockPos, Direction};

/// `BlockBehaviour.UPDATE_SHAPE_ORDER`
pub const UPDATE_SHAPE_ORDER: [Direction; 6] = [Direction::West, Direction::East, Direction::North, Direction::South, Direction::Down, Direction::Up];

/// `BlockStateBase.updateNeighbourShapes(level, pos, flags, limit)`
pub(crate) fn update_neighbour_shapes(c: &mut Client, state: u16, pos: BlockPos, flags: u32, limit: i32) {
    for direction in UPDATE_SHAPE_ORDER {
        let neighbour_pos = pos.relative(direction);
        // level.neighborShapeChanged(direction.getOpposite(), neighbourPos, pos, state, flags, limit)
        // → NeighborUpdater.executeShapeUpdate
        execute_shape_update(c, direction.opposite(), state, neighbour_pos, pos, flags, limit);
    }
}

/// `BlockStateBase.updateIndirectNeighbourShapes`: only `RedStoneWireBlock` (26.3:
/// `RedstoneWireBlock`) overrides it. For each horizontal side that is connected and not itself
/// wire, the wires diagonally below and above get a shape update from the block next to them.
pub(crate) fn update_indirect_neighbour_shapes(c: &mut Client, state: u16, pos: BlockPos, flags: u32, limit: i32) {
    let t = Table::get(c.v);
    if !t.is_block(state, "minecraft:redstone_wire") {
        return;
    }
    // Direction.Plane.HORIZONTAL
    for (direction, property) in [(Direction::North, "north"), (Direction::East, "east"), (Direction::South, "south"), (Direction::West, "west")] {
        // state.getValue(PROPERTY_BY_DIRECTION.get(direction))
        let side = t.prop(state, property).unwrap_or("none");
        let Some(pl) = c.play.as_ref() else { return };
        let beside = pos.relative(direction);
        let get = |p: BlockPos| pl.level.get(p.x, p.y, p.z);
        if side != "none" && !t.is_block(get(beside), "minecraft:redstone_wire") {
            let below = beside.below();
            if t.is_block(get(below), "minecraft:redstone_wire") {
                let neighbor_pos = below.relative(direction.opposite());
                let neighbor_state = get(neighbor_pos);
                // level.neighborShapeChanged(direction.getOpposite(), blockPos, neighborPos, ...)
                execute_shape_update(c, direction.opposite(), neighbor_state, below, neighbor_pos, flags, limit);
            }
            let Some(pl) = c.play.as_ref() else { return };
            let above = beside.above();
            if t.is_block(pl.level.get(above.x, above.y, above.z), "minecraft:redstone_wire") {
                let neighbor_pos = above.relative(direction.opposite());
                let neighbor_state = pl.level.get(neighbor_pos.x, neighbor_pos.y, neighbor_pos.z);
                execute_shape_update(c, direction.opposite(), neighbor_state, above, neighbor_pos, flags, limit);
            }
        }
    }
}

/// `NeighborUpdater.executeShapeUpdate(level, direction, pos, neighbourPos, neighbourState, flags, limit)`
fn execute_shape_update(c: &mut Client, direction: Direction, neighbour_state: u16, pos: BlockPos, neighbour_pos: BlockPos, flags: u32, limit: i32) {
    let t = Table::get(c.v);
    let Some(pl) = c.play.as_ref() else { return };
    let state = pl.level.get(pos.x, pos.y, pos.z);
    if flags & 128 != 0 && t.is_block(state, "minecraft:redstone_wire") {
        return;
    }
    let new_state = match super::blocks::Lv::new(c) {
        Some(lv) => super::blocks::update_shape(&lv, state, pos, direction, neighbour_pos, neighbour_state),
        None => return,
    };
    // Block.updateOrDestroy(state, newState, level, pos, flags, limit)
    if new_state != state {
        if t.is_air(new_state) {
            // if (!level.isClientSide()) level.destroyBlock(...)
        } else {
            super::level::set_block_limited(c, pos, new_state, flags & !32, limit);
        }
    }
}
