//! The client's light engine, ported from `net.minecraft.world.level.lighting` (client side:
//! the client never calls `propagateLightSources`; it starts from the server's light data and
//! re-propagates after block changes). Identical on 26.1.2 / 26.2 / 26.3 (26.1.2 only has
//! `getLightBlockInto` for `getLightDampeningInto`, which the engine does not call).
//!
//! * [`engine`] — `LightEngine`, `BlockLightEngine`, `SkyLightEngine`, `QueueEntry`
//! * [`storage`] — `DataLayer`, `DataLayerStorageMap`, `LayerLightSectionStorage` (block / sky)
//! * [`sources`] — `ChunkSkyLightSources`
//! * [`props`] — per-state light properties and the face occlusion table from the game
//! * [`longset`] — fastutil `LongOpenHashSet` (iteration order of `blockNodesToCheck`)
//!
//! The client driver (`ClientLevel` light queue, `ClientPacketListener` light data,
//! `LevelChunk.setBlockState`) is in `super::light`.

pub mod engine;
#[cfg(test)]
mod golden;
pub mod longset;
pub mod pos;
pub mod props;
pub mod sources;
pub mod storage;

use engine::{LightChunkGetter, LightEngine};
use pos::section_as_long;
use storage::DataLayer;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LightLayer {
    Sky,
    Block,
}

/// `LevelLightEngine` (the client's: `new LevelLightEngine(chunkCache, true, hasSkyLight)`).
pub struct LevelLightEngine {
    pub block: Option<LightEngine>,
    pub sky: Option<LightEngine>,
    /// `levelHeightAccessor.getMinSectionY()` and `getSectionsCount()`
    min_section_y: i32,
    sections_count: i32,
}

impl LevelLightEngine {
    pub fn new(min_y: i32, height: i32, has_block_light: bool, has_sky_light: bool) -> LevelLightEngine {
        LevelLightEngine {
            block: has_block_light.then(|| LightEngine::new(false, min_y)),
            sky: has_sky_light.then(|| LightEngine::new(true, min_y)),
            min_section_y: min_y >> 4,
            sections_count: height >> 4,
        }
    }

    fn engines(&mut self) -> impl Iterator<Item = &mut LightEngine> {
        self.block.iter_mut().chain(self.sky.iter_mut())
    }

    pub fn check_block(&mut self, x: i32, y: i32, z: i32) {
        self.engines().for_each(|e| e.check_block(x, y, z));
    }

    pub fn has_light_work(&self) -> bool {
        self.sky.as_ref().is_some_and(|e| e.has_light_work()) || self.block.as_ref().is_some_and(|e| e.has_light_work())
    }

    pub fn run_light_updates(&mut self, g: &dyn LightChunkGetter) -> i32 {
        let mut count = 0;
        if let Some(e) = &mut self.block {
            count += e.run_light_updates(g);
        }
        if let Some(e) = &mut self.sky {
            count += e.run_light_updates(g);
        }
        count
    }

    pub fn update_section_status(&mut self, sx: i32, sy: i32, sz: i32, section_empty: bool) {
        let node = section_as_long(sx, sy, sz);
        self.engines().for_each(|e| e.update_section_status(node, section_empty));
    }

    pub fn set_light_enabled(&mut self, g: &dyn LightChunkGetter, cx: i32, cz: i32, enable: bool) {
        if let Some(e) = &mut self.block {
            e.set_light_enabled(g, cx, cz, enable);
        }
        if let Some(e) = &mut self.sky {
            e.set_light_enabled(g, cx, cz, enable);
        }
    }

    pub fn queue_section_data(&mut self, layer: LightLayer, sx: i32, sy: i32, sz: i32, data: Option<DataLayer>) {
        let e = match layer {
            LightLayer::Block => &mut self.block,
            LightLayer::Sky => &mut self.sky,
        };
        if let Some(e) = e {
            e.queue_section_data(section_as_long(sx, sy, sz), data);
        }
    }

    pub fn retain_data(&mut self, cx: i32, cz: i32, retain: bool) {
        self.engines().for_each(|e| e.retain_data(cx, cz, retain));
    }

    /// `getLayerListener(layer).getLightValue(pos)` (the dummy listener answers 0)
    pub fn get_light_value(&self, layer: LightLayer, x: i32, y: i32, z: i32) -> i32 {
        let e = match layer {
            LightLayer::Block => &self.block,
            LightLayer::Sky => &self.sky,
        };
        e.as_ref().map(|e| e.get_light_value(x, y, z)).unwrap_or(0)
    }

    /// `getRawBrightness(pos, skyDampen)`
    pub fn get_raw_brightness(&self, x: i32, y: i32, z: i32, sky_dampen: i32) -> i32 {
        let sky = match &self.sky {
            None => 0,
            Some(e) => e.get_light_value(x, y, z) - sky_dampen,
        };
        let block = self.block.as_ref().map(|e| e.get_light_value(x, y, z)).unwrap_or(0);
        block.max(sky)
    }

    pub fn get_light_section_count(&self) -> i32 {
        self.sections_count + 2
    }

    pub fn get_min_light_section(&self) -> i32 {
        self.min_section_y - 1
    }

    pub fn get_max_light_section(&self) -> i32 {
        self.get_min_light_section() + self.get_light_section_count()
    }
}
