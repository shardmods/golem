//! The client's view of the world: loaded chunks of block states.
pub mod section;
pub use section::{Section, StateId};

use golem::wire::{BlockPos, Rd, Res};
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

/// Chunk coordinates hash well with a single multiply; SipHash is wasted here.
#[derive(Default)]
pub struct ChunkHasher(u64);
impl Hasher for ChunkHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 = (self.0 ^ *b as u64).wrapping_mul(0x100000001b3);
        }
    }
    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.0 = i.wrapping_mul(0x9E3779B97F4A7C15).rotate_left(29);
    }
}

#[inline]
fn key(cx: i32, cz: i32) -> u64 {
    ((cx as u32 as u64) << 32) | cz as u32 as u64
}

pub struct Chunk {
    pub sections: Box<[Section]>,
}

/// Loaded block states of one dimension.
pub struct Level {
    chunks: HashMap<u64, Chunk, BuildHasherDefault<ChunkHasher>>,
    /// Dimension's `min_y` and `height` (multiples of 16).
    pub min_y: i32,
    pub height: i32,
    pub global_bits: u8,
    pub biome_bits: u8,
    /// State returned outside loaded chunks / build height (vanilla: VOID_AIR / AIR).
    pub void_air: StateId,
    pub air: StateId,
}

impl Level {
    pub fn new(min_y: i32, height: i32, global_bits: u8, biome_bits: u8, air: StateId, void_air: StateId) -> Self {
        Level { chunks: HashMap::default(), min_y, height, global_bits, biome_bits, air, void_air }
    }
    #[inline]
    pub fn section_count(&self) -> usize {
        (self.height >> 4) as usize
    }
    pub fn chunk_count(&self) -> usize {
        self.chunks.len()
    }
    #[inline]
    pub fn has_chunk(&self, cx: i32, cz: i32) -> bool {
        self.chunks.contains_key(&key(cx, cz))
    }
    /// `ClientboundLevelChunkWithLightPacket`'s section buffer.
    pub fn load_chunk(&mut self, cx: i32, cz: i32, section_data: &[u8]) -> Res<()> {
        let mut r = Rd::new(section_data);
        let mut sections = Vec::with_capacity(self.section_count());
        for _ in 0..self.section_count() {
            sections.push(Section::read(&mut r, self.global_bits, self.biome_bits)?);
        }
        self.chunks.insert(key(cx, cz), Chunk { sections: sections.into_boxed_slice() });
        Ok(())
    }
    pub fn unload_chunk(&mut self, cx: i32, cz: i32) {
        self.chunks.remove(&key(cx, cz));
    }
    pub fn clear(&mut self) {
        self.chunks.clear();
    }
    /// `Level.getBlockState`: void air outside build height, the empty chunk's void air when unloaded.
    #[inline]
    pub fn get(&self, x: i32, y: i32, z: i32) -> StateId {
        let sy = (y - self.min_y) >> 4;
        if sy < 0 || sy >= (self.height >> 4) {
            return self.void_air;
        }
        match self.chunks.get(&key(x >> 4, z >> 4)) {
            Some(c) => c.sections[sy as usize].get((((y & 15) as usize) << 8) | (((z & 15) as usize) << 4) | (x & 15) as usize),
            None => self.void_air,
        }
    }
    #[inline]
    pub fn get_pos(&self, p: BlockPos) -> StateId {
        self.get(p.x, p.y, p.z)
    }
    /// Section `index` (0 = the lowest) of a loaded chunk.
    #[inline]
    pub fn section(&self, cx: i32, cz: i32, index: usize) -> Option<&Section> {
        self.chunks.get(&key(cx, cz)).and_then(|c| c.sections.get(index))
    }
    #[inline]
    pub fn section_mut(&mut self, cx: i32, cz: i32, index: usize) -> Option<&mut Section> {
        self.chunks.get_mut(&key(cx, cz)).and_then(|c| c.sections.get_mut(index))
    }
    /// Returns the previous state, or None when the position is not in a loaded chunk.
    pub fn set(&mut self, x: i32, y: i32, z: i32, s: StateId) -> Option<StateId> {
        let sy = (y - self.min_y) >> 4;
        if sy < 0 || sy >= (self.height >> 4) {
            return None;
        }
        let c = self.chunks.get_mut(&key(x >> 4, z >> 4))?;
        Some(c.sections[sy as usize].set((((y & 15) as usize) << 8) | (((z & 15) as usize) << 4) | (x & 15) as usize, s))
    }
}
