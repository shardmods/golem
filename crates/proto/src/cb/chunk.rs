//! Chunk and light packets. These dominate traffic, so everything here borrows from the
//! frame: decoding validates structure and records slices, nothing is copied.

use crate::codec::bad;
use crate::types::ChunkPos;
use golem::nbt::{NbtRd, Tag};
use golem::version::Version;
use golem::wire::{BlockPos, Rd, Res, WireError, Wr};

/// Big-endian `long[]` borrowed from the frame.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Longs<'a>(pub &'a [u8]);
impl<'a> Longs<'a> {
    #[inline]
    pub fn len(&self) -> usize {
        self.0.len() / 8
    }
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    #[inline]
    pub fn get(&self, i: usize) -> u64 {
        u64::from_be_bytes(self.0[i * 8..i * 8 + 8].try_into().unwrap())
    }
    pub fn iter(&self) -> impl Iterator<Item = u64> + 'a {
        self.0.chunks_exact(8).map(|c| u64::from_be_bytes(c.try_into().unwrap()))
    }
    pub fn to_vec(&self) -> Vec<u64> {
        self.iter().collect()
    }
}
impl std::fmt::Debug for Longs<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Longs[{}]", self.len())
    }
}

fn read_longs<'a>(r: &mut Rd<'a>) -> Res<Longs<'a>> {
    let n = r.len()?;
    Ok(Longs(r.take(n.checked_mul(8).ok_or(WireError::Bad("long array too long"))?)?))
}

/// A bit set borrowed from the frame: a long array (≤ 26.2) or a little-endian byte array (26.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BitSetRef<'a> {
    Longs(Longs<'a>),
    Bytes(&'a [u8]),
}
impl<'a> BitSetRef<'a> {
    fn dec(r: &mut Rd<'a>, v: Version) -> Res<Self> {
        if v >= Version::V26_3 {
            Ok(BitSetRef::Bytes(r.bytes()?))
        } else {
            Ok(BitSetRef::Longs(read_longs(r)?))
        }
    }
    fn enc(&self, w: &mut Wr) {
        match self {
            BitSetRef::Longs(l) => {
                w.varint(l.len() as i32);
                w.raw(l.0)
            }
            BitSetRef::Bytes(b) => w.bytes(b),
        }
    }
    #[inline]
    pub fn get(&self, bit: usize) -> bool {
        match self {
            BitSetRef::Longs(l) => bit / 64 < l.len() && l.get(bit / 64) >> (bit % 64) & 1 != 0,
            BitSetRef::Bytes(b) => bit / 8 < b.len() && b[bit / 8] >> (bit % 8) & 1 != 0,
        }
    }
    pub fn count_ones(&self) -> usize {
        match self {
            BitSetRef::Longs(l) => l.iter().map(|x| x.count_ones() as usize).sum(),
            BitSetRef::Bytes(b) => b.iter().map(|x| x.count_ones() as usize).sum(),
        }
    }
    pub fn to_longs(&self) -> Vec<u64> {
        match self {
            BitSetRef::Longs(l) => l.to_vec(),
            BitSetRef::Bytes(b) => b
                .chunks(8)
                .map(|c| {
                    let mut a = [0u8; 8];
                    a[..c.len()].copy_from_slice(c);
                    u64::from_le_bytes(a)
                })
                .collect(),
        }
    }
}

/// `ClientboundLightUpdatePacketData`. Mask bit `i` refers to section `i - 1` counted from
/// the bottom of the world (bit 0 is the section below the world).
#[derive(Clone, Debug, PartialEq)]
pub struct LightData<'a> {
    pub sky_y_mask: BitSetRef<'a>,
    pub block_y_mask: BitSetRef<'a>,
    pub empty_sky_y_mask: BitSetRef<'a>,
    pub empty_block_y_mask: BitSetRef<'a>,
    sky_count: usize,
    sky_raw: &'a [u8],
    block_count: usize,
    block_raw: &'a [u8],
}
/// Iterator over 2048-byte nibble arrays.
pub struct LightArrays<'a> {
    r: Rd<'a>,
    left: usize,
}
impl<'a> Iterator for LightArrays<'a> {
    type Item = &'a [u8];
    fn next(&mut self) -> Option<&'a [u8]> {
        if self.left == 0 {
            return None;
        }
        self.left -= 1;
        self.r.bytes().ok()
    }
}
fn read_arrays<'a>(r: &mut Rd<'a>) -> Res<(usize, &'a [u8])> {
    let n = r.len()?;
    let start = r.pos;
    for _ in 0..n {
        let len = r.len()?;
        if len > 2048 {
            return bad("light array longer than 2048");
        }
        r.take(len)?;
    }
    Ok((n, &r.buf[start..r.pos]))
}
impl<'a> LightData<'a> {
    pub fn dec(r: &mut Rd<'a>, v: Version) -> Res<Self> {
        let sky_y_mask = BitSetRef::dec(r, v)?;
        let block_y_mask = BitSetRef::dec(r, v)?;
        let empty_sky_y_mask = BitSetRef::dec(r, v)?;
        let empty_block_y_mask = BitSetRef::dec(r, v)?;
        let (sky_count, sky_raw) = read_arrays(r)?;
        let (block_count, block_raw) = read_arrays(r)?;
        Ok(LightData { sky_y_mask, block_y_mask, empty_sky_y_mask, empty_block_y_mask, sky_count, sky_raw, block_count, block_raw })
    }
    pub fn enc(&self, w: &mut Wr, _v: Version) {
        self.sky_y_mask.enc(w);
        self.block_y_mask.enc(w);
        self.empty_sky_y_mask.enc(w);
        self.empty_block_y_mask.enc(w);
        w.varint(self.sky_count as i32);
        w.raw(self.sky_raw);
        w.varint(self.block_count as i32);
        w.raw(self.block_raw);
    }
    /// Sky light arrays, one per set bit of `sky_y_mask`, in ascending bit order.
    pub fn sky_updates(&self) -> LightArrays<'a> {
        LightArrays { r: Rd::new(self.sky_raw), left: self.sky_count }
    }
    /// Block light arrays, one per set bit of `block_y_mask`, in ascending bit order.
    pub fn block_updates(&self) -> LightArrays<'a> {
        LightArrays { r: Rd::new(self.block_raw), left: self.block_count }
    }
}

/// `ClientboundLightUpdatePacket`.
#[derive(Clone, Debug, PartialEq)]
pub struct LightUpdate<'a> {
    pub x: i32,
    pub z: i32,
    pub light: LightData<'a>,
}
impl<'a> LightUpdate<'a> {
    pub fn dec(r: &mut Rd<'a>, v: Version) -> Res<Self> {
        Ok(LightUpdate { x: r.varint()?, z: r.varint()?, light: LightData::dec(r, v)? })
    }
    pub fn enc(&self, w: &mut Wr, v: Version) {
        w.varint(self.x);
        w.varint(self.z);
        self.light.enc(w, v);
    }
}

/// Global-palette sizes needed to walk section data: `Mth.ceillog2(registry size)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaletteLayout {
    /// ceil(log2(number of block states)).
    pub block_state_bits: u8,
    /// ceil(log2(number of biomes in the synced `worldgen/biome` registry)).
    pub biome_bits: u8,
}
/// Number of block states in the vanilla game, per version (26.1, 26.2, 26.3). Note 26.3
/// crosses 2^15, so its global block palette is 16 bits wide.
pub const VANILLA_BLOCK_STATE_COUNT: [usize; 3] = [29873, 32366, 35723];
impl PaletteLayout {
    /// Layout for a vanilla server of version `v` whose `worldgen/biome` registry (as synced
    /// by `RegistryData` during configuration) has `biome_count` entries.
    pub fn vanilla(v: Version, biome_count: usize) -> Self {
        Self::new(VANILLA_BLOCK_STATE_COUNT[v.idx()], biome_count)
    }
    pub fn new(block_state_count: usize, biome_count: usize) -> Self {
        PaletteLayout { block_state_bits: ceil_log2(block_state_count), biome_bits: ceil_log2(biome_count) }
    }
}
/// `Mth.ceillog2`.
pub fn ceil_log2(n: usize) -> u8 {
    if n <= 1 {
        0
    } else {
        (usize::BITS - (n - 1).leading_zeros()) as u8
    }
}

/// The palette of one paletted container.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteRef<'a> {
    /// Every entry has this registry id; no storage follows.
    Single(i32),
    /// Storage holds indices into this list of varint registry ids.
    Indirect { count: usize, raw: &'a [u8] },
    /// Storage holds registry ids directly.
    Global,
}

/// One `PalettedContainer` as written on the wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Paletted<'a> {
    /// The bits-per-entry byte as sent.
    pub wire_bits: u8,
    /// Bits per entry actually used by the storage (`Configuration.bitsInMemory`).
    pub bits: u8,
    /// Number of entries: 4096 for block states, 64 for biomes.
    pub entries: u16,
    pub palette: PaletteRef<'a>,
    pub storage: Longs<'a>,
}
impl<'a> Paletted<'a> {
    /// `entry_bits_axis`: 4 for block states, 2 for biomes.
    fn dec(r: &mut Rd<'a>, biomes: bool, layout: PaletteLayout) -> Res<Self> {
        let wire_bits = r.u8()?;
        let entries: usize = if biomes { 64 } else { 4096 };
        // Strategy.getConfigurationForBitCount
        let (bits, kind) = if biomes {
            match wire_bits {
                0 => (0, 0),
                1..=3 => (wire_bits, 1),
                _ => (layout.biome_bits, 2),
            }
        } else {
            match wire_bits {
                0 => (0, 0),
                1..=4 => (4, 1),
                5..=8 => (wire_bits, 1),
                _ => (layout.block_state_bits, 2),
            }
        };
        let palette = match kind {
            0 => PaletteRef::Single(r.varint()?),
            1 => {
                let count = r.len()?;
                let start = r.pos;
                for _ in 0..count {
                    r.varint()?;
                }
                PaletteRef::Indirect { count, raw: &r.buf[start..r.pos] }
            }
            _ => PaletteRef::Global,
        };
        let longs = if bits == 0 {
            0
        } else {
            let per = 64 / bits as usize;
            entries.div_ceil(per)
        };
        let storage = Longs(r.take(longs * 8)?);
        Ok(Paletted { wire_bits, bits, entries: entries as u16, palette, storage })
    }
    /// Palette entries (registry ids) for `Indirect`; a single entry for `Single`; empty for `Global`.
    pub fn palette_ids(&self) -> Vec<i32> {
        match self.palette {
            PaletteRef::Single(id) => vec![id],
            PaletteRef::Indirect { count, raw } => {
                let mut r = Rd::new(raw);
                (0..count).map(|_| r.varint().unwrap_or(0)).collect()
            }
            PaletteRef::Global => Vec::new(),
        }
    }
    /// Raw storage value at `index` (a palette index, or a registry id for `Global`).
    #[inline]
    pub fn raw_at(&self, index: usize) -> u32 {
        if self.bits == 0 {
            return 0;
        }
        let per = 64 / self.bits as usize;
        let long = self.storage.get(index / per);
        ((long >> ((index % per) * self.bits as usize)) & ((1u64 << self.bits) - 1)) as u32
    }
    /// Registry id at `index` (blocks: `(y << 8) | (z << 4) | x`; biomes: `(y << 4) | (z << 2) | x`).
    pub fn get(&self, index: usize) -> i32 {
        match self.palette {
            PaletteRef::Single(id) => id,
            PaletteRef::Global => self.raw_at(index) as i32,
            PaletteRef::Indirect { .. } => {
                let ids = self.palette_ids();
                ids.get(self.raw_at(index) as usize).copied().unwrap_or(0)
            }
        }
    }
    /// Resolve every entry to its registry id. `out` must hold `entries` values.
    pub fn unpack(&self, out: &mut [i32]) {
        let n = (self.entries as usize).min(out.len());
        match self.palette {
            PaletteRef::Single(id) => out[..n].fill(id),
            _ => {
                let ids = self.palette_ids();
                let global = matches!(self.palette, PaletteRef::Global);
                let bits = self.bits as usize;
                let per = 64 / bits;
                let mask = (1u64 << bits) - 1;
                let mut i = 0;
                'outer: for long in self.storage.iter() {
                    let mut l = long;
                    for _ in 0..per {
                        if i >= n {
                            break 'outer;
                        }
                        let raw = (l & mask) as usize;
                        out[i] = if global { raw as i32 } else { ids.get(raw).copied().unwrap_or(0) };
                        l >>= bits;
                        i += 1;
                    }
                }
            }
        }
    }
}

/// One `LevelChunkSection` (16×16×16).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Section<'a> {
    pub non_empty_block_count: i16,
    pub fluid_count: i16,
    pub states: Paletted<'a>,
    pub biomes: Paletted<'a>,
}

/// Walks the sections of a chunk data buffer, bottom section first.
pub struct Sections<'a> {
    r: Rd<'a>,
    layout: PaletteLayout,
    failed: bool,
}
impl<'a> Sections<'a> {
    pub fn new(data: &'a [u8], layout: PaletteLayout) -> Self {
        Sections { r: Rd::new(data), layout, failed: false }
    }
    /// Bytes not yet consumed (0 after the last section of a well-formed buffer).
    pub fn remaining(&self) -> usize {
        self.r.remaining()
    }
}
impl<'a> Iterator for Sections<'a> {
    type Item = Res<Section<'a>>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.failed || self.r.remaining() == 0 {
            return None;
        }
        let mut go = || -> Res<Section<'a>> {
            Ok(Section {
                non_empty_block_count: self.r.i16()?,
                fluid_count: self.r.i16()?,
                states: Paletted::dec(&mut self.r, false, self.layout)?,
                biomes: Paletted::dec(&mut self.r, true, self.layout)?,
            })
        };
        let res = go();
        if res.is_err() {
            self.failed = true;
        }
        Some(res)
    }
}

/// Walks the biome containers of a `ClientboundChunksBiomesPacket` buffer.
pub fn biome_containers<'a>(data: &'a [u8], layout: PaletteLayout) -> impl Iterator<Item = Res<Paletted<'a>>> + 'a {
    let mut r = Rd::new(data);
    let mut failed = false;
    std::iter::from_fn(move || {
        if failed || r.remaining() == 0 {
            return None;
        }
        let res = Paletted::dec(&mut r, true, layout);
        failed = res.is_err();
        Some(res)
    })
}

/// A block entity shipped with a chunk.
#[derive(Clone, Debug, PartialEq)]
pub struct ChunkBlockEntity {
    /// `(x & 15) << 4 | (z & 15)` within the chunk.
    pub packed_xz: u8,
    pub y: i16,
    /// Id into `minecraft:block_entity_type`.
    pub kind: i32,
    pub tag: Option<Tag>,
}
impl ChunkBlockEntity {
    pub fn pos(&self, chunk_x: i32, chunk_z: i32) -> BlockPos {
        BlockPos::new(chunk_x * 16 + (self.packed_xz >> 4) as i32, self.y as i32, chunk_z * 16 + (self.packed_xz & 15) as i32)
    }
}

/// `ClientboundLevelChunkWithLightPacket`.
#[derive(Clone, Debug, PartialEq)]
pub struct LevelChunkWithLight<'a> {
    pub x: i32,
    pub z: i32,
    heightmap_count: usize,
    heightmaps_raw: &'a [u8],
    /// Concatenated `LevelChunkSection`s; walk with [`LevelChunkWithLight::sections`].
    pub data: &'a [u8],
    block_entity_count: usize,
    block_entities_raw: &'a [u8],
    pub light: LightData<'a>,
}
impl<'a> LevelChunkWithLight<'a> {
    pub fn dec(r: &mut Rd<'a>, v: Version) -> Res<Self> {
        let x = r.i32()?;
        let z = r.i32()?;
        let heightmap_count = r.len()?;
        let start = r.pos;
        for _ in 0..heightmap_count {
            r.varint()?;
            read_longs(r)?;
        }
        let heightmaps_raw = &r.buf[start..r.pos];
        let data = r.bytes()?;
        if data.len() > 2097152 {
            return bad("chunk buffer larger than 2 MiB");
        }
        let block_entity_count = r.len()?;
        let start = r.pos;
        for _ in 0..block_entity_count {
            r.take(3)?;
            r.varint()?;
            r.skip_nbt()?;
        }
        let block_entities_raw = &r.buf[start..r.pos];
        let light = LightData::dec(r, v)?;
        Ok(LevelChunkWithLight { x, z, heightmap_count, heightmaps_raw, data, block_entity_count, block_entities_raw, light })
    }
    pub fn enc(&self, w: &mut Wr, v: Version) {
        w.i32(self.x);
        w.i32(self.z);
        w.varint(self.heightmap_count as i32);
        w.raw(self.heightmaps_raw);
        w.bytes(self.data);
        w.varint(self.block_entity_count as i32);
        w.raw(self.block_entities_raw);
        self.light.enc(w, v);
    }
    /// `(Heightmap.Types id, packed heights)`: 1 world_surface, 4 motion_blocking,
    /// 5 motion_blocking_no_leaves (the client-synced ones).
    pub fn heightmaps(&self) -> impl Iterator<Item = (i32, Longs<'a>)> + 'a {
        let mut r = Rd::new(self.heightmaps_raw);
        (0..self.heightmap_count).filter_map(move |_| Some((r.varint().ok()?, read_longs(&mut r).ok()?)))
    }
    pub fn sections(&self, layout: PaletteLayout) -> Sections<'a> {
        Sections::new(self.data, layout)
    }
    pub fn block_entity_count(&self) -> usize {
        self.block_entity_count
    }
    pub fn block_entities(&self) -> impl Iterator<Item = ChunkBlockEntity> + 'a {
        let mut r = Rd::new(self.block_entities_raw);
        (0..self.block_entity_count).filter_map(move |_| {
            let packed_xz = r.u8().ok()?;
            let y = r.i16().ok()?;
            let kind = r.varint().ok()?;
            let tag = match r.nbt().ok()? {
                Tag::End => None,
                t => Some(t),
            };
            Some(ChunkBlockEntity { packed_xz, y, kind, tag })
        })
    }
}

/// One entry of `ClientboundChunksBiomesPacket`.
#[derive(Clone, Debug, PartialEq)]
pub struct ChunkBiomeData<'a> {
    pub pos: ChunkPos,
    /// Concatenated biome containers; walk with [`biome_containers`].
    pub buffer: &'a [u8],
}
/// `ClientboundChunksBiomesPacket`.
#[derive(Clone, Debug, PartialEq)]
pub struct ChunksBiomes<'a> {
    pub chunks: Vec<ChunkBiomeData<'a>>,
}
impl<'a> ChunksBiomes<'a> {
    pub fn dec(r: &mut Rd<'a>, _v: Version) -> Res<Self> {
        let n = r.len()?;
        let mut chunks = Vec::with_capacity(n.min(r.remaining()));
        for _ in 0..n {
            let l = r.i64()?;
            chunks.push(ChunkBiomeData { pos: ChunkPos { x: l as i32, z: (l >> 32) as i32 }, buffer: r.bytes()? });
        }
        Ok(ChunksBiomes { chunks })
    }
    pub fn enc(&self, w: &mut Wr, v: Version) {
        use crate::codec::C;
        w.varint(self.chunks.len() as i32);
        for c in &self.chunks {
            ChunkPos::enc(&c.pos, w, v);
            w.bytes(c.buffer);
        }
    }
}
