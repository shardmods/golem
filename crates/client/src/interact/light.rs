//! The client level's light: the client's own `LevelLightEngine` (`super::lighting`), driven the
//! way the real client drives it.
//!
//! * `ClientPacketListener.handleLevelChunkWithLight` / `handleLightUpdatePacket` /
//!   `handleForgetLevelChunk` queue work on the level (`ClientLevel.queueLightUpdate`):
//!   `applyLightData` (`readSectionList` → `queueSectionData`, `setLightEnabled`),
//!   `enableChunkLight` (`updateSectionStatus` per section) and `queueLightRemoval`; dropping a
//!   chunk turns its light off at once (`ClientLevel.unload`).
//! * `LevelChunk.replaceWithPacketData` → `initializeLightSources` ([`on_chunk_loaded`]).
//! * `LevelChunk.setBlockState` → `updateSectionStatus`, `ChunkSkyLightSources.update`,
//!   `checkBlock` ([`on_set_block_state`], from `level::chunk_set_block_state`).
//! * Every frame after the ticks, `ClientLevel.update()`: `pollLightUpdates` then
//!   `runLightUpdates` ([`update`], from `Client::input(Frame)`).
//!
//! Reads (`getRawBrightness`) see the engine's visible data, which changes only when the light
//! updates run. Exactly two interaction results read light: `CropBlock.canSurvive`
//! (`hasSufficientLight`: raw brightness >= 8, also the pitcher crop's lower half) and
//! `MushroomBlock.canSurvive` (raw brightness < 13). Everything else that reads light (crop /
//! sapling / bamboo growth, ice and snow melting) is a server-side random tick.

use super::lighting::engine::LightChunkGetter;
use super::lighting::props::LightProps;
use super::lighting::sources::{ChunkBlocks, ChunkSkyLightSources};
use super::lighting::storage::DataLayer;
use super::lighting::{LevelLightEngine, LightLayer};
use crate::client::Client;
use golem_math::BlockPos;
use golem_proto::cb::CbPlayPacket as CP;
use golem_world::Level;
use std::collections::{HashMap, VecDeque};

/// One `Runnable` of `ClientLevel.lightUpdateQueue`.
enum Task {
    /// `applyLightData(x, z, lightData, scheduleRebuild)`, then for a chunk packet
    /// `enableChunkLight` when the chunk is (still) loaded.
    Apply { x: i32, z: i32, sky: Vec<(i32, Option<DataLayer>)>, block: Vec<(i32, Option<DataLayer>)>, enable_chunk: bool },
    /// `queueLightRemoval`
    Remove { x: i32, z: i32 },
}

pub struct Light {
    /// None until the first use after a new `ClientLevel` (login, dimension change).
    engine: Option<LevelLightEngine>,
    /// `dimensionType().hasSkyLight()` of the level
    has_sky: bool,
    /// `ChunkSkyLightSources` of every loaded chunk
    sources: HashMap<(i32, i32), ChunkSkyLightSources>,
    queue: VecDeque<Task>,
}

impl Default for Light {
    fn default() -> Self {
        Light { engine: None, has_sky: true, sources: HashMap::new(), queue: VecDeque::new() }
    }
}

/// `LevelChunk.getBlockState(pos)` (world coordinates): air outside the build height and in
/// sections that have only air.
fn chunk_block_state(level: &Level, air: u16, x: i32, y: i32, z: i32) -> u16 {
    let index = (y >> 4) - (level.min_y >> 4);
    if index < 0 || index >= level.section_count() as i32 {
        return air;
    }
    match level.section(x >> 4, z >> 4, index as usize) {
        Some(s) if s.non_empty != 0 => level.get(x, y, z),
        _ => air,
    }
}

/// `ClientChunkCache` as the light engine's `LightChunkGetter`.
struct Getter<'a> {
    level: &'a Level,
    sources: &'a HashMap<(i32, i32), ChunkSkyLightSources>,
    props: &'static LightProps,
}

impl LightChunkGetter for Getter<'_> {
    fn props(&self) -> &LightProps {
        self.props
    }
    fn get_state(&self, x: i32, y: i32, z: i32) -> u16 {
        if !self.level.has_chunk(x >> 4, z >> 4) {
            return self.props.bedrock;
        }
        chunk_block_state(self.level, self.props.air, x, y, z)
    }
    fn sources(&self, cx: i32, cz: i32) -> Option<&ChunkSkyLightSources> {
        self.sources.get(&(cx, cz))
    }
}

/// One loaded chunk as `ChunkSkyLightSources` sees it.
struct ChunkView<'a> {
    level: &'a Level,
    cx: i32,
    cz: i32,
    air: u16,
}

impl ChunkBlocks for ChunkView<'_> {
    fn section_count(&self) -> usize {
        self.level.section_count()
    }
    fn min_y(&self) -> i32 {
        self.level.min_y
    }
    fn has_only_air(&self, index: usize) -> bool {
        self.level.section(self.cx, self.cz, index).map(|s| s.non_empty == 0).unwrap_or(true)
    }
    fn section_state(&self, index: usize, x: i32, y: i32, z: i32) -> u16 {
        self.level.section(self.cx, self.cz, index).map(|s| s.get(((y << 8) | (z << 4) | x) as usize)).unwrap_or(self.air)
    }
    fn get_block_state(&self, x: i32, y: i32, z: i32) -> u16 {
        chunk_block_state(self.level, self.air, (self.cx << 4) | (x & 15), y, (self.cz << 4) | (z & 15))
    }
}

impl Light {
    pub fn clear(&mut self) {
        self.engine = None;
        self.sources.clear();
        self.queue.clear();
    }

    /// `getLayerListener(SKY).getLightValue(pos)`
    pub fn sky(&self, pos: BlockPos) -> i32 {
        match &self.engine {
            Some(e) => e.get_light_value(LightLayer::Sky, pos.x, pos.y, pos.z),
            // a fresh engine: no sections, every column above its (absent) data
            None => {
                if self.has_sky {
                    15
                } else {
                    0
                }
            }
        }
    }

    /// `getLayerListener(BLOCK).getLightValue(pos)`
    pub fn block(&self, pos: BlockPos) -> i32 {
        match &self.engine {
            Some(e) => e.get_light_value(LightLayer::Block, pos.x, pos.y, pos.z),
            None => 0,
        }
    }

    /// `LevelLightEngine.getRawBrightness(pos, skyDampen)`
    pub fn raw_brightness(&self, pos: BlockPos, darkening: i32) -> i32 {
        match &self.engine {
            Some(e) => e.get_raw_brightness(pos.x, pos.y, pos.z, darkening),
            None => (if self.has_sky { 15 - darkening } else { 0 }).max(0),
        }
    }

    /// Whether any light work is queued or pending (`ClientLevel` queue or the engines).
    pub fn has_work(&self) -> bool {
        !self.queue.is_empty() || self.engine.as_ref().is_some_and(|e| e.has_light_work())
    }
}

/// The engine of the current level, created on first use (`new ClientChunkCache` →
/// `new LevelLightEngine(this, true, hasSkyLight)`), and the pieces the engine reads.
fn parts(c: &mut Client) -> Option<(&mut LevelLightEngine, &mut HashMap<(i32, i32), ChunkSkyLightSources>, &mut VecDeque<Task>, &Level)> {
    let pl = c.play.as_ref()?;
    let light = &mut c.interact.light;
    let has_sky = light.has_sky;
    let engine = light.engine.get_or_insert_with(|| LevelLightEngine::new(pl.level.min_y, pl.level.height, true, has_sky));
    Some((engine, &mut light.sources, &mut light.queue, &pl.level))
}

/// `readSectionList` at packet time: (section y, data) for every section the masks name.
fn read_section_list(
    x: i32,
    z: i32,
    min_light_section: i32,
    light_section_count: i32,
    mask: &golem_proto::cb::chunk::BitSetRef<'_>,
    empty_mask: &golem_proto::cb::chunk::BitSetRef<'_>,
    updates: &mut dyn Iterator<Item = &[u8]>,
) -> Vec<(i32, Option<DataLayer>)> {
    let _ = (x, z);
    let mut out = Vec::new();
    for i in 0..light_section_count {
        let have_data = mask.get(i as usize);
        let have_empty = empty_mask.get(i as usize);
        if have_data || have_empty {
            let data = if have_data { updates.next().map(DataLayer::from_bytes).unwrap_or_else(DataLayer::new) } else { DataLayer::new() };
            out.push((min_light_section + i, Some(data)));
        }
    }
    out
}

fn queue_light_data(c: &mut Client, x: i32, z: i32, d: &golem_proto::cb::chunk::LightData, enable_chunk: bool) {
    let Some(pl) = c.play.as_ref() else { return };
    let min_light_section = (pl.level.min_y >> 4) - 1;
    let count = pl.level.section_count() as i32 + 2;
    let sky = read_section_list(x, z, min_light_section, count, &d.sky_y_mask, &d.empty_sky_y_mask, &mut d.sky_updates());
    let block = read_section_list(x, z, min_light_section, count, &d.block_y_mask, &d.empty_block_y_mask, &mut d.block_updates());
    c.interact.light.queue.push_back(Task::Apply { x, z, sky, block, enable_chunk });
}

pub(crate) fn on_packet(c: &mut Client, p: &CP) {
    match p {
        // a new ClientLevel (and light engine): on login, and on a respawn into another
        // dimension (interact's `dimension` still holds the old one here)
        CP::Login(l) => {
            c.interact.light.clear();
            c.interact.light.has_sky = c.dimension_has_skylight(l.spawn_info.dimension_type as i32);
        }
        CP::Respawn(r) if r.spawn_info.dimension != c.interact.dimension => {
            c.interact.light.clear();
            c.interact.light.has_sky = c.dimension_has_skylight(r.spawn_info.dimension_type as i32);
        }
        // handleLevelChunkWithLight: updateLevelChunk (the core, then on_chunk_loaded), then
        // queueLightUpdate(applyLightData + enableChunkLight)
        CP::LevelChunkWithLight(p) => queue_light_data(c, p.x, p.z, &p.light, true),
        CP::LightUpdate(p) => queue_light_data(c, p.x, p.z, &p.light, false),
        CP::ForgetLevelChunk(p) => {
            let (x, z) = (p.pos.x, p.pos.z);
            // ClientChunkCache.drop → ClientLevel.unload: setLightEnabled(pos, false); the chunk
            // (and its sky light sources) is gone for the engine
            if c.play.as_ref().is_some_and(|pl| pl.level.has_chunk(x, z)) {
                let props = LightProps::get(c.v);
                if let Some((engine, sources, _, level)) = parts(c) {
                    let g = Getter { level, sources, props };
                    engine.set_light_enabled(&g, x, z, false);
                    sources.remove(&(x, z));
                }
            }
            c.interact.light.queue.push_back(Task::Remove { x, z });
        }
        _ => {}
    }
}

/// `LevelChunk.replaceWithPacketData` → `initializeLightSources()` (`ChunkSkyLightSources.fillFrom`).
pub(crate) fn on_chunk_loaded(c: &mut Client, x: i32, z: i32) {
    let props = LightProps::get(c.v);
    let Some((_, sources, _, level)) = parts(c) else { return };
    let view = ChunkView { level, cx: x, cz: z, air: props.air };
    let s = sources.entry((x, z)).or_insert_with(|| ChunkSkyLightSources::new(level.min_y));
    s.fill_from(props, &view);
}

/// The light part of `LevelChunk.setBlockState` (after the section changed).
pub(crate) fn on_set_block_state(c: &mut Client, pos: BlockPos, old: u16, state: u16, was_empty: bool, is_empty: bool) {
    let props = LightProps::get(c.v);
    let Some((engine, sources, _, level)) = parts(c) else { return };
    if was_empty != is_empty {
        engine.update_section_status(pos.x >> 4, pos.y >> 4, pos.z >> 4, is_empty);
    }
    if props.has_different_light_properties(old, state) {
        let (cx, cz) = (pos.x >> 4, pos.z >> 4);
        if let Some(s) = sources.get_mut(&(cx, cz)) {
            let view = ChunkView { level, cx, cz, air: props.air };
            s.update(props, &view, pos.x & 15, pos.y, pos.z & 15);
        }
        engine.check_block(pos.x, pos.y, pos.z);
    }
}

/// `ClientLevel.update()`: `pollLightUpdates()` then `runLightUpdates()`.
pub(crate) fn update(c: &mut Client) {
    let props = LightProps::get(c.v);
    let Some((engine, sources, queue, level)) = parts(c) else { return };
    // pollLightUpdates
    let size = queue.len();
    let per_frame = if size < 1000 { (size / 10).max(10) } else { size };
    for _ in 0..per_frame {
        let Some(task) = queue.pop_front() else { break };
        run_task(engine, sources, level, props, task);
    }
    let g = Getter { level, sources, props };
    engine.run_light_updates(&g);
}

fn run_task(engine: &mut LevelLightEngine, sources: &HashMap<(i32, i32), ChunkSkyLightSources>, level: &Level, props: &'static LightProps, task: Task) {
    let g = Getter { level, sources, props };
    match task {
        Task::Apply { x, z, sky, block, enable_chunk } => {
            for (sy, data) in sky {
                engine.queue_section_data(LightLayer::Sky, x, sy, z, data);
            }
            for (sy, data) in block {
                engine.queue_section_data(LightLayer::Block, x, sy, z, data);
            }
            engine.set_light_enabled(&g, x, z, true);
            // enableChunkLight(chunk, x, z) when getChunk(x, z, false) != null
            if enable_chunk && level.has_chunk(x, z) {
                let min_section = level.min_y >> 4;
                for i in 0..level.section_count() {
                    let empty = level.section(x, z, i).map(|s| s.non_empty == 0).unwrap_or(true);
                    engine.update_section_status(x, min_section + i as i32, z, empty);
                }
            }
        }
        Task::Remove { x, z } => {
            engine.set_light_enabled(&g, x, z, false);
            for sy in engine.get_min_light_section()..engine.get_max_light_section() {
                engine.queue_section_data(LightLayer::Block, x, sy, z, None);
                engine.queue_section_data(LightLayer::Sky, x, sy, z, None);
            }
            let min_section = level.min_y >> 4;
            for i in 0..level.section_count() as i32 {
                engine.update_section_status(x, min_section + i, z, true);
            }
        }
    }
}
