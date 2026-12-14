//! The client level's block entities as far as interaction needs them: which positions hold one,
//! their last synced data (`ClientboundLevelChunkWithLightPacket`, `ClientboundBlockEntityDataPacket`)
//! and the client-side state that changes shapes (`ShulkerBoxBlockEntity`'s lid animation, driven
//! by `ClientboundBlockEventPacket` and ticked by the client).
//!
//! Creation and removal follow `LevelChunk.setBlockState`: a block entity is removed when the
//! block changes to another block, and a fresh (empty) one is created when the new state has one.

use super::world::Table;
use crate::client::Client;
use golem::nbt::Tag;
use golem_math::{BlockPos, Direction, AABB};
use golem_proto::cb::CbPlayPacket as CP;
use std::collections::HashMap;

/// `ShulkerBoxBlockEntity.AnimationStatus`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ShulkerStatus {
    #[default]
    Closed,
    Opening,
    Opened,
    Closing,
}

/// One block entity.
#[derive(Clone, Debug, Default)]
pub struct BlockEntity {
    /// `minecraft:block_entity_type` network id when the server named it.
    pub kind: Option<i32>,
    /// The last data the server sent (`loadWithComponents`); None for one the client created.
    pub tag: Option<Tag>,
    pub shulker_status: ShulkerStatus,
    pub shulker_progress: f32,
    pub shulker_progress_old: f32,
    /// `ComparatorBlockEntity.output`
    pub comparator_output: i32,
    /// `JukeboxBlockEntity.item` (the `RecordItem` tag; None = empty)
    pub jukebox_item: Option<Tag>,
    /// `JukeboxSongPlayer.song` as its length in ticks (Some = playing) and `ticksSinceSongStarted`
    pub jukebox_song: Option<i32>,
    pub jukebox_ticks: i64,
}

impl BlockEntity {
    /// A top-level field of the synced data.
    pub fn field(&self, key: &str) -> Option<&Tag> {
        match &self.tag {
            Some(Tag::Compound(v)) => v.iter().find(|(k, _)| k == key).map(|(_, t)| t),
            _ => None,
        }
    }
}

#[derive(Default)]
pub struct BlockEntities {
    map: HashMap<BlockPos, BlockEntity>,
    /// Block-entity collision shapes and suffocation for the movement sim (`SimWorld::block_shapes`).
    pub shapes: crate::simworld::LevelShapes,
}

impl BlockEntities {
    /// `level.getBlockEntity(pos)`
    pub fn get(&self, pos: BlockPos) -> Option<&BlockEntity> {
        self.map.get(&pos)
    }
    pub fn get_mut(&mut self, pos: BlockPos) -> Option<&mut BlockEntity> {
        self.map.get_mut(&pos)
    }
    pub fn clear(&mut self) {
        self.map.clear();
        self.shapes.shapes.clear();
        self.shapes.not_closed.clear();
    }
    fn remove_chunk(&mut self, cx: i32, cz: i32) {
        self.map.retain(|p, _| (p.x >> 4) != cx || (p.z >> 4) != cz);
        self.shapes.shapes.retain(|p, _| (p.x >> 4) != cx || (p.z >> 4) != cz);
        self.shapes.not_closed.retain(|p| (p.x >> 4) != cx || (p.z >> 4) != cz);
    }
    /// Keep `shapes[pos]` in step with the block entity at `pos` and the state there.
    fn refresh_shape(&mut self, t: &Table, pos: BlockPos, state: u16) {
        let shulker = self.map.get(&pos).filter(|_| t.instance_of(state, "ShulkerBoxBlock"));
        match shulker {
            Some(e) if e.shulker_progress != 0.0 => {
                let b = shulker_box_shape(t, e, state);
                self.shapes.shapes.insert(pos, golem_math::VoxelShape::create(b.min_x, b.min_y, b.min_z, b.max_x, b.max_y, b.max_z));
            }
            _ => {
                self.shapes.shapes.remove(&pos);
            }
        }
        // isClosed(): animationStatus == CLOSED
        if shulker.is_some_and(|e| e.shulker_status != ShulkerStatus::Closed) {
            self.shapes.not_closed.insert(pos);
        } else {
            self.shapes.not_closed.remove(&pos);
        }
    }
}

/// Clientbound packets that carry block entity data.
pub(crate) fn on_packet(c: &mut Client, p: &CP) {
    match p {
        // a new ClientLevel: on login, and on a respawn into another dimension (interact's
        // `dimension` still holds the old one here)
        CP::Login(_) => c.interact.block_entities.clear(),
        CP::Respawn(p) if p.spawn_info.dimension != c.interact.dimension => c.interact.block_entities.clear(),
        CP::LevelChunkWithLight(p) => {
            // replaceWithPacketData: the chunk's block entities are the packet's
            let be = &mut c.interact.block_entities;
            be.remove_chunk(p.x, p.z);
            for e in p.block_entities() {
                let pos = e.pos(p.x, p.z);
                be.map.insert(BlockPos::new(pos.x, pos.y, pos.z), BlockEntity { kind: Some(e.kind), tag: e.tag, ..Default::default() });
            }
        }
        CP::ForgetLevelChunk(p) => c.interact.block_entities.remove_chunk(p.pos.x, p.pos.z),
        CP::BlockEntityData(p) => {
            let pos = BlockPos::new(p.pos.x, p.pos.y, p.pos.z);
            load_data(c, pos, Some(p.kind), p.tag.clone());
        }
        CP::BlockEvent(p) => {
            // ClientLevel.blockEvent → state.triggerEvent → blockEntity.triggerEvent
            let pos = BlockPos::new(p.pos.x, p.pos.y, p.pos.z);
            let t = Table::get(c.v);
            let Some(pl) = c.play.as_ref() else { return };
            let state = pl.level.get(pos.x, pos.y, pos.z);
            if t.instance_of(state, "ShulkerBoxBlock") {
                if let Some(e) = c.interact.block_entities.map.get_mut(&pos) {
                    shulker_trigger_event(e, p.b0 as i32, p.b1 as i32);
                }
                c.interact.block_entities.refresh_shape(t, pos, state);
            }
        }
        _ => {}
    }
}

/// `ClientPacketListener.handleBlockEntityData`: `level.getBlockEntity(pos, type).ifPresent(be ->
/// be.loadWithComponents(tag))` (the golden replay passes no type).
pub(crate) fn load_data(c: &mut Client, pos: BlockPos, kind: Option<i32>, tag: Tag) {
    let t = Table::get(c.v);
    let state = c.play.as_ref().map(|pl| pl.level.get(pos.x, pos.y, pos.z)).unwrap_or(0);
    let Some(e) = c.interact.block_entities.map.get_mut(&pos) else { return };
    if kind.is_some() {
        e.kind = kind;
    }
    if t.instance_of(state, "ComparatorBlock") {
        // ComparatorBlockEntity.loadAdditional: output = getIntOr("OutputSignal", 0)
        e.comparator_output = tag.get("OutputSignal").and_then(Tag::as_i64).map_or(0, |v| v as i32);
    } else if t.instance_of(state, "JukeboxBlock") {
        jukebox_load(t, e, &tag);
    }
    e.tag = Some(tag);
}

/// `JukeboxBlockEntity.loadAdditional(input)`
fn jukebox_load(t: &Table, e: &mut BlockEntity, tag: &Tag) {
    // RecordItem (ItemStack.CODEC), else EMPTY
    let new_item = tag.get("RecordItem").cloned();
    // !item.isEmpty() && !isSameItemSameComponents(newItem, item): jukeboxSongPlayer.stop(...)
    if e.jukebox_item.is_some() && new_item != e.jukebox_item {
        e.jukebox_song = None;
        e.jukebox_ticks = 0;
    }
    e.jukebox_item = new_item;
    // ticks_since_song_started.ifPresent(t -> JukeboxSong.fromStack(item).ifPresent(song -> setSongWithoutPlaying(song, t)))
    if let Some(ticks) = tag.get("ticks_since_song_started").and_then(Tag::as_i64) {
        let id = e.jukebox_item.as_ref().and_then(|i| i.get("id")).and_then(Tag::as_str);
        if let Some(length) = id.and_then(|id| t.jukebox_song_length(id)) {
            // setSongWithoutPlaying: only when !song.hasFinished(ticks)
            if ticks < length as i64 + 20 {
                e.jukebox_song = Some(length);
                e.jukebox_ticks = ticks;
            }
        }
    }
}

/// `LevelChunk.setBlockState` for the block entity at `pos` after `old` became `new`.
pub(crate) fn on_block_changed(c: &mut Client, pos: BlockPos, old: u16, new: u16) {
    if old == new {
        return;
    }
    let t = Table::get(c.v);
    let be = &mut c.interact.block_entities;
    // !oldState.is(newBlock) && oldState.hasBlockEntity(): removeBlockEntity(pos)
    if !t.same_block(old, new) && t.flags(old).has_block_entity() {
        be.map.remove(&pos);
    }
    // newState.hasBlockEntity(): the existing one gets the new state, or a new one is created
    if t.flags(new).has_block_entity() {
        be.map.entry(pos).or_default();
    }
    be.refresh_shape(t, pos, new);
}

/// `ShulkerBoxBlockEntity.triggerEvent(b0, b1)`
fn shulker_trigger_event(e: &mut BlockEntity, b0: i32, b1: i32) {
    if b0 == 1 {
        // openCount = b1
        if b1 == 0 {
            e.shulker_status = ShulkerStatus::Closing;
        }
        if b1 == 1 {
            e.shulker_status = ShulkerStatus::Opening;
        }
    }
}

/// The client's block entity tickers that matter (`level.tickBlockEntities()`, right after
/// `level.tickEntities()` in `Minecraft.tick`): `ShulkerBoxBlockEntity.tick` → `updateAnimation`
/// (lid progress, the opening lid pushing the player) and `JukeboxBlockEntity.tick`.
pub(crate) fn tick(c: &mut Client) {
    let t = Table::get(c.v);
    let Some(pl) = c.play.as_ref() else { return };
    // the lids that pushed this tick: their sweep box and direction (applied after the loop, in
    // the ticker order of the level; SEAM: golem's map order, which only matters for two lids
    // pushing the player in the same tick)
    let mut pushes: Vec<(AABB, Direction)> = Vec::new();
    let mut moved: Vec<(BlockPos, u16)> = Vec::new();
    for (pos, e) in c.interact.block_entities.map.iter_mut() {
        let state = pl.level.get(pos.x, pos.y, pos.z);
        if t.instance_of(state, "JukeboxBlock") {
            // JukeboxBlock.getTicker: only with HAS_RECORD; JukeboxBlockEntity.tick → songPlayer.tick
            if t.get_bool(state, "has_record") {
                if let Some(length) = e.jukebox_song {
                    if e.jukebox_ticks >= length as i64 + 20 {
                        // stop(): song = null, ticksSinceSongStarted = 0
                        e.jukebox_song = None;
                        e.jukebox_ticks = 0;
                    } else {
                        e.jukebox_ticks += 1;
                    }
                }
            }
            continue;
        }
        if !t.instance_of(state, "ShulkerBoxBlock") {
            continue;
        }
        // updateAnimation (doNeighborUpdates: neighbour updates are server-side on the client level)
        e.shulker_progress_old = e.shulker_progress;
        match e.shulker_status {
            ShulkerStatus::Closed => e.shulker_progress = 0.0,
            ShulkerStatus::Opening => {
                e.shulker_progress += 0.1f32;
                if e.shulker_progress >= 1.0 {
                    e.shulker_status = ShulkerStatus::Opened;
                    e.shulker_progress = 1.0;
                }
                // moveCollidedEntities: Shulker.getProgressDeltaAabb(1, facing, progressOld, progress, bottom centre)
                let facing = t.get_dir(state, "facing");
                let bb = progress_delta_aabb(1.0, facing, e.shulker_progress_old, e.shulker_progress, (pos.x as f64 + 0.5, pos.y as f64, pos.z as f64 + 0.5));
                pushes.push((bb, facing));
            }
            ShulkerStatus::Opened => e.shulker_progress = 1.0,
            ShulkerStatus::Closing => {
                e.shulker_progress -= 0.1f32;
                if e.shulker_progress <= 0.0 {
                    e.shulker_status = ShulkerStatus::Closed;
                    e.shulker_progress = 0.0;
                }
            }
        }
        if e.shulker_progress != e.shulker_progress_old || e.shulker_status == ShulkerStatus::Closed {
            moved.push((*pos, state));
        }
    }
    for (pos, state) in moved {
        c.interact.block_entities.refresh_shape(t, pos, state);
    }
    for (bb, facing) in pushes {
        // level.getEntities(null, aabb): the local player when its box meets the sweep (every
        // entity's push reaction is NORMAL for players). SEAM: other entities (a vehicle the
        // player rides) are not pushed here.
        let Some(pl) = c.play.as_mut() else { return };
        if !pl.player.get_bounding_box().intersects(&bb) {
            continue;
        }
        let delta = golem_math::Vec3::new(
            (bb.max_x - bb.min_x + 0.01) * facing.step_x() as f64,
            (bb.max_y - bb.min_y + 0.01) * facing.step_y() as f64,
            (bb.max_z - bb.min_z + 0.01) * facing.step_z() as f64,
        );
        let world = crate::entities::world::EntityWorld {
            base: crate::simworld::SimWorld { level: &pl.level, table: c.tags.state_table(c.v), border: &pl.border, block_shapes: Some(&c.interact.block_entities.shapes) },
            st: &c.entities,
            source: c.entities.player,
        };
        pl.player.shulker_box_push(&world, delta);
    }
}

/// `ShulkerBoxBlock.getShape`: with a block entity, `Shapes.create(be.getBoundingBox(state))`
/// (block-local); None when the block entity is missing (`Shapes.block()`).
pub fn shulker_box_shape(t: &Table, e: &BlockEntity, state: u16) -> AABB {
    // getProgress(1.0F) = lerp(1, progressOld, progress) = progress
    let progress = 0.5f32 * e.shulker_progress;
    let facing = t.get_dir(state, "facing");
    progress_aabb(1.0, facing, progress, (0.5, 0.0, 0.5))
}

/// `Shulker.getProgressAabb(size, direction, progressTo, position)` =
/// `getProgressDeltaAabb(size, direction, -1.0F, progressTo, position)`
pub fn progress_aabb(size: f32, direction: Direction, progress_to: f32, position: (f64, f64, f64)) -> AABB {
    progress_delta_aabb(size, direction, -1.0f32, progress_to, position)
}

/// `Shulker.getProgressDeltaAabb(size, direction, progressFrom, progressTo, position)`
pub fn progress_delta_aabb(size: f32, direction: Direction, progress_from: f32, progress_to: f32, position: (f64, f64, f64)) -> AABB {
    let s = size as f64;
    let mut bb = AABB::new(-s * 0.5, 0.0, -s * 0.5, s * 0.5, s, s * 0.5);
    let max_movement = progress_from.max(progress_to) as f64;
    let min_movement = progress_from.min(progress_to) as f64;
    let (sx, sy, sz) = (direction.step_x() as f64, direction.step_y() as f64, direction.step_z() as f64);
    bb = bb.expand_towards(sx * max_movement * s, sy * max_movement * s, sz * max_movement * s);
    bb = contract(&bb, -sx * (1.0 + min_movement) * s, -sy * (1.0 + min_movement) * s, -sz * (1.0 + min_movement) * s);
    AABB::new(bb.min_x + position.0, bb.min_y + position.1, bb.min_z + position.2, bb.max_x + position.0, bb.max_y + position.1, bb.max_z + position.2)
}

/// `AABB.contract(xa, ya, za)`
fn contract(bb: &AABB, xa: f64, ya: f64, za: f64) -> AABB {
    let (mut x0, mut y0, mut z0, mut x1, mut y1, mut z1) = (bb.min_x, bb.min_y, bb.min_z, bb.max_x, bb.max_y, bb.max_z);
    if xa < 0.0 {
        x0 -= xa;
    } else if xa > 0.0 {
        x1 -= xa;
    }
    if ya < 0.0 {
        y0 -= ya;
    } else if ya > 0.0 {
        y1 -= ya;
    }
    if za < 0.0 {
        z0 -= za;
    } else if za > 0.0 {
        z1 -= za;
    }
    AABB::new(x0, y0, z0, x1, y1, z1)
}
