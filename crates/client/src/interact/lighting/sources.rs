//! `ChunkSkyLightSources`: per column, the lowest y from which the sky shines straight down.

use super::props::LightProps;
use super::pos::{DOWN, UP};

/// The light engine's view of one loaded chunk (`LevelChunk` as `LightChunk` / `BlockGetter`).
pub trait ChunkBlocks {
    fn section_count(&self) -> usize;
    fn min_y(&self) -> i32;
    /// `LevelChunkSection.hasOnlyAir()`
    fn has_only_air(&self, index: usize) -> bool;
    /// `LevelChunkSection.getBlockState(x, y, z)` (local coordinates)
    fn section_state(&self, index: usize, x: i32, y: i32, z: i32) -> u16;
    /// `LevelChunk.getBlockState(pos)`: air outside the build height and in air-only sections.
    fn get_block_state(&self, x: i32, y: i32, z: i32) -> u16;
}

#[derive(Clone)]
pub struct ChunkSkyLightSources {
    /// `level.getMinY() - 1`
    min_y: i32,
    /// the heightmap's stored values (`value - minY`)
    heightmap: Box<[i32; 256]>,
}

#[inline]
fn index(x: i32, z: i32) -> usize {
    (x + z * 16) as usize
}

/// `isEdgeOccluded(topState, bottomState)`
fn is_edge_occluded(p: &LightProps, top: u16, bottom: u16) -> bool {
    if p.state(bottom).dampening != 0 {
        return true;
    }
    p.face_shape_occludes(p.occlusion_face(top, DOWN), p.occlusion_face(bottom, UP))
}

impl ChunkSkyLightSources {
    /// `new ChunkSkyLightSources(level)`
    pub fn new(level_min_y: i32) -> ChunkSkyLightSources {
        ChunkSkyLightSources { min_y: level_min_y - 1, heightmap: Box::new([0; 256]) }
    }

    /// `fillFrom(chunk)`
    pub fn fill_from(&mut self, p: &LightProps, chunk: &dyn ChunkBlocks) {
        let max_section_index = (0..chunk.section_count()).rev().find(|&i| !chunk.has_only_air(i));
        match max_section_index {
            None => self.fill(self.min_y),
            Some(top) => {
                for z in 0..16 {
                    for x in 0..16 {
                        let initial_edge_y = self.find_lowest_source_y(p, chunk, top, x, z).max(self.min_y);
                        self.set(index(x, z), initial_edge_y);
                    }
                }
            }
        }
    }

    fn find_lowest_source_y(&self, p: &LightProps, chunk: &dyn ChunkBlocks, top_section_index: usize, x: i32, z: i32) -> i32 {
        let section_y = |i: usize| (chunk.min_y() >> 4) + i as i32;
        let mut top_y = (section_y(top_section_index) + 1) << 4;
        let mut top_state = p.air;
        for section_index in (0..=top_section_index).rev() {
            if chunk.has_only_air(section_index) {
                top_state = p.air;
                top_y = section_y(section_index) << 4;
            } else {
                for y in (0..16).rev() {
                    let bottom_state = chunk.section_state(section_index, x, y, z);
                    if is_edge_occluded(p, top_state, bottom_state) {
                        return top_y;
                    }
                    top_state = bottom_state;
                    top_y -= 1;
                }
            }
        }
        self.min_y
    }

    /// `update(level, x, y, z)` with the chunk as the block getter (x, z local).
    pub fn update(&mut self, p: &LightProps, chunk: &dyn ChunkBlocks, x: i32, y: i32, z: i32) -> bool {
        let upper_edge_y = y + 1;
        let index = index(x, z);
        let current = self.get(index);
        if upper_edge_y < current {
            return false;
        }
        let top_state = chunk.get_block_state(x, y + 1, z);
        let middle_state = chunk.get_block_state(x, y, z);
        if self.update_edge(p, chunk, index, current, y + 1, top_state, x, y, z, middle_state) {
            return true;
        }
        let bottom_state = chunk.get_block_state(x, y - 1, z);
        self.update_edge(p, chunk, index, current, y, middle_state, x, y - 1, z, bottom_state)
    }

    #[allow(clippy::too_many_arguments)]
    fn update_edge(&mut self, p: &LightProps, chunk: &dyn ChunkBlocks, index: usize, old_top_edge_y: i32, top_y: i32, top_state: u16, bx: i32, by: i32, bz: i32, bottom_state: u16) -> bool {
        let checked_edge_y = top_y;
        if is_edge_occluded(p, top_state, bottom_state) {
            if checked_edge_y > old_top_edge_y {
                self.set(index, checked_edge_y);
                return true;
            }
        } else if checked_edge_y == old_top_edge_y {
            let v = self.find_lowest_source_below(p, chunk, bx, by, bz, bottom_state);
            self.set(index, v);
            return true;
        }
        false
    }

    fn find_lowest_source_below(&self, p: &LightProps, chunk: &dyn ChunkBlocks, x: i32, start_y: i32, z: i32, start_state: u16) -> i32 {
        let mut top_y = start_y;
        let mut bottom_y = start_y - 1;
        let mut top_state = start_state;
        while bottom_y >= self.min_y {
            let bottom_state = chunk.get_block_state(x, bottom_y, z);
            if is_edge_occluded(p, top_state, bottom_state) {
                return top_y;
            }
            top_state = bottom_state;
            top_y = bottom_y;
            bottom_y -= 1;
        }
        self.min_y
    }

    /// `getLowestSourceY(x, z)` (local)
    #[inline]
    pub fn get_lowest_source_y(&self, x: i32, z: i32) -> i32 {
        self.extend_sources_below_world(self.get(index(x, z)))
    }

    /// `getHighestLowestSourceY()`
    pub fn get_highest_lowest_source_y(&self) -> i32 {
        let max = self.heightmap.iter().copied().max().unwrap_or(i32::MIN);
        self.extend_sources_below_world(max + self.min_y)
    }

    fn fill(&mut self, lowest_source_y: i32) {
        let v = lowest_source_y - self.min_y;
        self.heightmap.iter_mut().for_each(|h| *h = v);
    }

    #[inline]
    fn set(&mut self, index: usize, value: i32) {
        self.heightmap[index] = value - self.min_y;
    }

    #[inline]
    fn get(&self, index: usize) -> i32 {
        self.heightmap[index] + self.min_y
    }

    #[inline]
    fn extend_sources_below_world(&self, value: i32) -> i32 {
        if value == self.min_y {
            i32::MIN
        } else {
            value
        }
    }
}
