//! One 16x16x16 chunk section of block states, kept bit-packed like vanilla's
//! `PalettedContainer` (so a loaded world costs ~1-2 KB per non-trivial section instead of 8 KB),
//! with O(1) reads.

use golem::wire::{Rd, Res, WireError};

/// Global block-state id.
pub type StateId = u16;

#[derive(Clone, Debug)]
pub struct Section {
    /// `nonEmptyBlockCount` as sent by the server (maintained on writes).
    pub non_empty: i16,
    /// Empty = direct (values are global ids). One entry = uniform section.
    palette: Vec<StateId>,
    bits: u8,
    values_per_long: u8,
    mask: u64,
    data: Vec<u64>,
}

/// `idx / vpl` without a hardware divide (it is in every block read): `(idx * M[vpl]) >> 32`
/// with `M[v] = floor((2^32 - 1) / v) + 1`, exact for every `idx < 2^20` and `v <= 64` (tested
/// exhaustively for the index range used here).
const DIV_MAGIC: [u64; 65] = {
    let mut m = [0u64; 65];
    let mut v = 1;
    while v <= 64 {
        m[v] = (u32::MAX as u64 / v as u64) + 1;
        v += 1;
    }
    m
};

#[inline(always)]
fn div_vpl(idx: usize, vpl: u8) -> usize {
    ((idx as u64 * DIV_MAGIC[vpl as usize]) >> 32) as usize
}

#[inline]
fn longs_for(bits: u8, entries: usize) -> usize {
    if bits == 0 {
        0
    } else {
        entries.div_ceil((64 / bits) as usize)
    }
}

impl Section {
    pub fn uniform(state: StateId) -> Self {
        Section { non_empty: 0, palette: vec![state], bits: 0, values_per_long: 0, mask: 0, data: Vec::new() }
    }

    /// Reads `LevelChunkSection.read`: counts, block states container, biome container (skipped).
    /// `global_bits` = ceillog2(number of block states), `biome_global_bits` likewise for biomes.
    pub fn read(r: &mut Rd, global_bits: u8, biome_global_bits: u8) -> Res<Section> {
        let non_empty = r.i16()?;
        let _fluid_count = r.i16()?;
        let wire_bits = r.u8()?;
        let (bits, palette) = match wire_bits {
            0 => (0u8, vec![r.varint()? as StateId]),
            1..=8 => {
                let n = r.len()?;
                let mut p = Vec::with_capacity(n.min(256));
                for _ in 0..n {
                    p.push(r.varint()? as StateId);
                }
                (wire_bits.max(4), p)
            }
            _ => (global_bits, Vec::new()),
        };
        let n = longs_for(bits, 4096);
        let raw = r.take(n * 8)?;
        let mut data = Vec::with_capacity(n);
        for c in raw.chunks_exact(8) {
            data.push(u64::from_be_bytes(c.try_into().unwrap()));
        }
        // Biomes: 4x4x4 container, never needed by the simulation.
        let bb = r.u8()?;
        let bbits = match bb {
            0 => {
                r.varint()?;
                0
            }
            1..=3 => {
                let n = r.len()?;
                for _ in 0..n {
                    r.varint()?;
                }
                bb
            }
            _ => biome_global_bits,
        };
        r.take(longs_for(bbits, 64) * 8)?;
        let s = Section {
            non_empty,
            palette,
            bits,
            values_per_long: if bits == 0 { 0 } else { 64 / bits },
            mask: if bits == 0 { 0 } else { (1u64 << bits) - 1 },
            data,
        };
        if s.bits != 0 && !s.palette.is_empty() && s.palette.len() > (1usize << s.bits) {
            return Err(WireError::Bad("palette larger than its bit width"));
        }
        Ok(s)
    }

    #[inline]
    fn raw(&self, idx: usize) -> u64 {
        let vpl = self.values_per_long as usize;
        let cell = div_vpl(idx, self.values_per_long);
        (self.data[cell] >> ((idx - cell * vpl) * self.bits as usize)) & self.mask
    }

    /// Index = (y << 8) | (z << 4) | x, all in 0..16.
    #[inline]
    pub fn get(&self, idx: usize) -> StateId {
        if self.bits == 0 {
            return self.palette[0];
        }
        let v = self.raw(idx);
        if self.palette.is_empty() {
            v as StateId
        } else {
            // A hostile server could index past the palette; vanilla throws, we read air-ish 0.
            self.palette.get(v as usize).copied().unwrap_or(0)
        }
    }

    #[inline]
    pub fn is_uniform(&self) -> Option<StateId> {
        if self.bits == 0 {
            Some(self.palette[0])
        } else {
            None
        }
    }

    fn repack(&mut self, bits: u8, direct: bool) {
        let mut data = vec![0u64; longs_for(bits, 4096)];
        let vpl = (64 / bits) as usize;
        for idx in 0..4096 {
            let v = if direct { self.get(idx) as u64 } else if self.bits == 0 { 0 } else { self.raw(idx) };
            let cell = idx / vpl;
            data[cell] |= v << ((idx - cell * vpl) * bits as usize);
        }
        if direct {
            self.palette.clear();
        }
        self.bits = bits;
        self.values_per_long = 64 / bits;
        self.mask = (1u64 << bits) - 1;
        self.data = data;
    }

    /// Returns the previous state.
    pub fn set(&mut self, idx: usize, state: StateId) -> StateId {
        let old = self.get(idx);
        if old == state {
            return old;
        }
        let v = if self.bits != 0 && self.palette.is_empty() {
            state as u64
        } else {
            match self.palette.iter().position(|s| *s == state) {
                Some(i) => i as u64,
                None => {
                    let i = self.palette.len();
                    if i >= (1usize << self.bits) || self.bits == 0 {
                        if self.bits >= 8 {
                            self.repack(16, true);
                        } else {
                            self.repack(if self.bits == 0 { 4 } else { self.bits + 1 }, false);
                        }
                    }
                    if self.palette.is_empty() && self.bits == 16 {
                        state as u64
                    } else {
                        self.palette.push(state);
                        i as u64
                    }
                }
            }
        };
        let vpl = self.values_per_long as usize;
        let cell = idx / vpl;
        let sh = (idx - cell * vpl) * self.bits as usize;
        self.data[cell] = (self.data[cell] & !(self.mask << sh)) | (v << sh);
        old
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn div_magic_is_exact() {
        for v in 1..=64u8 {
            for idx in 0..(1usize << 16) {
                assert_eq!(div_vpl(idx, v), idx / v as usize, "{idx} / {v}");
            }
        }
    }
    #[test]
    fn set_get_through_all_widths() {
        let mut s = Section::uniform(0);
        let mut model = vec![0u16; 4096];
        let mut x = 12345u32;
        for i in 0..40000 {
            x = x.wrapping_mul(1664525).wrapping_add(1013904223);
            let idx = (x >> 8) as usize % 4096;
            // grow the number of distinct states over time
            let st = ((x >> 20) % (1 + i / 40)) as u16;
            assert_eq!(s.set(idx, st), model[idx]);
            model[idx] = st;
        }
        for i in 0..4096 {
            assert_eq!(s.get(i), model[i]);
        }
    }
}
