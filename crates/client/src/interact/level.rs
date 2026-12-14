//! `ClientLevel.setBlock` / `Level.setBlock` on the client: block changes made by predicted
//! actions, the server-verified states behind them, and their roll-back.

use super::shape_update;
use super::world::Table;
use crate::client::Client;
use golem_math::shapes::{join_is_not_empty, BooleanOp};
use golem_math::{mth, BlockPos, Vec3, VoxelShape};

/// `ClientLevel.setBlock(pos, state, flags)` (`updateLimit` 512): returns whether the block
/// changed. While a prediction is running the old state is retained as the server's.
pub(crate) fn set_block(c: &mut Client, pos: BlockPos, state: u16, flags: u32) -> bool {
    set_block_limited(c, pos, state, flags, 512)
}

pub(crate) fn set_block_limited(c: &mut Client, pos: BlockPos, state: u16, flags: u32, update_limit: i32) -> bool {
    let predicting = c.interact.pred.is_predicting();
    // Level.setBlock → LevelChunk.setBlockState: null when unloaded / out of bounds / unchanged.
    let Some(old) = chunk_set_block_state(c, pos, state) else { return false };
    super::block_entities::on_block_changed(c, pos, old, state);
    // (flags & 1) → updateNeighborsAt: a no-op on the client level.
    if flags & 16 == 0 && update_limit > 0 {
        let neighbour_flags = flags & !34;
        shape_update::update_indirect_neighbour_shapes(c, old, pos, neighbour_flags, update_limit - 1);
        shape_update::update_neighbour_shapes(c, state, pos, neighbour_flags, update_limit - 1);
        shape_update::update_indirect_neighbour_shapes(c, state, pos, neighbour_flags, update_limit - 1);
    }
    if predicting {
        let player_pos = c.play.as_ref().map(|pl| pl.player.position()).unwrap_or(Vec3::ZERO);
        c.interact.pred.retain_known_server_state(pos, old, player_pos);
    }
    true
}

/// `LevelChunk.setBlockState(pos, state, flags)` for the client: the section's state and its
/// non-air count, the light engine (`updateSectionStatus`, `ChunkSkyLightSources.update`,
/// `checkBlock`). Returns the old state, or None when nothing changed (unloaded chunk, outside
/// the build height, the same state, or air into an air-only section).
pub(crate) fn chunk_set_block_state(c: &mut Client, pos: BlockPos, state: u16) -> Option<u16> {
    let props = super::lighting::props::LightProps::get(c.v);
    let pl = c.play.as_mut()?;
    let lv = &mut pl.level;
    let index = (pos.y >> 4) - (lv.min_y >> 4);
    if index < 0 || index >= lv.section_count() as i32 {
        return None;
    }
    let (cx, cz) = (pos.x >> 4, pos.z >> 4);
    let was_empty = lv.section(cx, cz, index as usize)?.non_empty == 0;
    if was_empty && props.state(state).is_air {
        return None;
    }
    let old = lv.set(pos.x, pos.y, pos.z, state)?;
    if old == state {
        return None;
    }
    let section = lv.section_mut(cx, cz, index as usize)?;
    if !props.state(old).is_air {
        section.non_empty -= 1;
    }
    if !props.state(state).is_air {
        section.non_empty += 1;
    }
    let is_empty = section.non_empty == 0;
    super::light::on_set_block_state(c, pos, old, state, was_empty, is_empty);
    Some(old)
}

/// `LevelChunkSection.setBlockState` without anything else: the state and the section's non-air
/// count (for building test levels block by block the way the JVM rigs do).
#[cfg(test)]
pub(crate) fn section_set_block_state(level: &mut golem_world::Level, v: golem::version::Version, x: i32, y: i32, z: i32, state: u16) {
    let props = super::lighting::props::LightProps::get(v);
    let index = (y >> 4) - (level.min_y >> 4);
    let Some(old) = level.set(x, y, z, state) else { return };
    if let Some(section) = level.section_mut(x >> 4, z >> 4, index as usize) {
        section.non_empty += props.state(state).is_air as i16 ^ 1;
        section.non_empty -= props.state(old).is_air as i16 ^ 1;
    }
}

/// `ClientLevel.setServerVerifiedBlockState(pos, state, 19)`: a block update from the server.
/// Returns true when it only updated the state remembered behind a running prediction (the
/// level itself is then left alone).
pub(crate) fn set_server_verified_block_state(c: &mut Client, pos: BlockPos, state: u16) -> bool {
    c.interact.pred.update_known_server_state(pos, state)
}

/// `Entity.isColliding(pos, state)` for the local player.
fn player_is_colliding(c: &Client, pos: BlockPos, state: u16) -> bool {
    let t = Table::get(c.v);
    let Some(pl) = c.play.as_ref() else { return false };
    // getCollisionShape(level, pos, CollisionContext.of(player)): context-dependent collision
    // shapes (scaffolding, powder snow) use their context-free form here.
    let shape = t.collision(state);
    if shape.is_empty() {
        return false;
    }
    let bb = pl.player.get_bounding_box();
    let player_shape = VoxelShape::create(bb.min_x, bb.min_y, bb.min_z, bb.max_x, bb.max_y, bb.max_z);
    let off = t.collision_offset(state, pos);
    join_is_not_empty(shape.moved_with_offset(off, pos), player_shape.view(), BooleanOp::And)
}

/// `ClientLevel.syncBlockState(pos, state, playerPos)`
pub(crate) fn sync_block_state(c: &mut Client, pos: BlockPos, state: u16, player_pos: Option<Vec3>) {
    let Some(pl) = c.play.as_mut() else { return };
    let old_state = pl.level.get(pos.x, pos.y, pos.z);
    if old_state != state {
        // setBlock(pos, state, 19): no neighbour shape updates, not a prediction
        if let Some(old) = chunk_set_block_state(c, pos, state) {
            super::block_entities::on_block_changed(c, pos, old, state);
        }
        if let Some(pp) = player_pos {
            if player_is_colliding(c, pos, state) {
                // player.absSnapTo(x, y, z)
                let pl = c.play.as_mut().unwrap();
                let cx = mth::clamp(pp.x, -3.0E7, 3.0E7);
                let cz = mth::clamp(pp.z, -3.0E7, 3.0E7);
                pl.player.xo = cx;
                pl.player.yo = pp.y;
                pl.player.zo = cz;
                pl.player.set_pos(cx, pp.y, cz);
            }
        }
    }
}
