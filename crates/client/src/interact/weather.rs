//! Rain on the client level, for `Entity.isInRain()` (riptide tridents: `TridentItem.use` /
//! `releaseUsing` check `isInWaterOrRain()`): `Level.isRainingAt(pos)` =
//! `precipitationAt(pos) == RAIN` with
//!
//! * the rain level (`ClientPacketListener.handleGameEvent`: START_RAINING / STOP_RAINING /
//!   RAIN_LEVEL_CHANGE → `Level.setRainLevel`, which sets `oRainLevel` and `rainLevel`),
//! * `canSeeSky(pos)` = sky light >= 15 (the client light engine, `light.rs`),
//! * the MOTION_BLOCKING heightmap, computed from the client level's blocks on demand (the
//!   client keeps its heightmaps equal to that: `Heightmap.update` on every `setBlockState`),
//! * the biome (`BiomeManager.getBiome` with the login's hashed seed over the chunks' biome
//!   containers) and its climate (`Biome.getPrecipitationAt`; the vanilla datapack's values in
//!   `data/biome_climate_<ver>.txt`, made by `golden/gen_biome_climate.py` from the jar).

use crate::client::Client;
use golem_math::{mth, BlockPos};
use golem_proto::cb::chunk::{biome_containers, PaletteLayout};
use golem_proto::cb::CbPlayPacket as CP;
use golem_proto::Version;
use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Default)]
pub struct Weather {
    /// `Level.oRainLevel`, `Level.rainLevel`
    o_rain_level: f32,
    rain_level: f32,
    /// `BiomeManager.biomeZoomSeed` (the spawn info's hashed seed)
    biome_zoom_seed: i64,
    /// `Level.getSeaLevel()` (spawn info)
    sea_level: i32,
    /// (chunk x, chunk z) → per section (bottom first) the 4×4×4 biome network ids,
    /// index `(y << 4) | (z << 2) | x`
    biomes: HashMap<(i32, i32), Vec<[u16; 64]>>,
}

impl Weather {
    /// `Level.getRainLevel(a)` = `Mth.lerp(a, oRainLevel, rainLevel)`
    fn rain_level(&self, a: f32) -> f32 {
        mth::lerpf(a, self.o_rain_level, self.rain_level)
    }

    /// `Level.setRainLevel(rainLevel)`
    fn set_rain_level(&mut self, rain_level: f32) {
        let clamped = mth::clampf(rain_level, 0.0, 1.0);
        self.o_rain_level = clamped;
        self.rain_level = clamped;
    }

    fn new_level(&mut self, seed: i64, sea_level: i32) {
        // a new ClientLevel: rain level 0 (the server sends the weather after the login)
        self.o_rain_level = 0.0;
        self.rain_level = 0.0;
        self.biome_zoom_seed = seed;
        self.sea_level = sea_level;
        self.biomes.clear();
    }
}

pub(crate) fn on_packet(c: &mut Client, p: &CP) {
    match p {
        CP::Login(p) => {
            c.interact.weather.new_level(p.spawn_info.seed, p.spawn_info.sea_level);
            return;
        }
        // a new ClientLevel only on a dimension change (interact's `dimension` still holds the
        // old one here)
        CP::Respawn(r) if r.spawn_info.dimension != c.interact.dimension => {
            c.interact.weather.new_level(r.spawn_info.seed, r.spawn_info.sea_level);
            return;
        }
        // handleGameEvent
        CP::GameEvent(g) => {
            let w = &mut c.interact.weather;
            match g.event {
                1 => w.set_rain_level(0.0),
                2 => w.set_rain_level(1.0),
                7 => w.set_rain_level(g.param),
                _ => {}
            }
            return;
        }
        _ => {}
    }
    let Some(pl) = c.play.as_ref() else { return };
    let layout = PaletteLayout { block_state_bits: pl.level.global_bits, biome_bits: pl.level.biome_bits };
    let w = &mut c.interact.weather;
    match p {
        CP::LevelChunkWithLight(p) => {
            let mut sections = Vec::new();
            for s in p.sections(layout) {
                let Ok(s) = s else { break };
                sections.push(unpack(&s.biomes));
            }
            w.biomes.insert((p.x, p.z), sections);
        }
        // handleChunksBiomes → LevelChunk.replaceBiomes: every section's container
        CP::ChunksBiomes(p) => {
            for chunk in &p.chunks {
                let Some(sections) = w.biomes.get_mut(&(chunk.pos.x, chunk.pos.z)) else { continue };
                for (i, b) in biome_containers(chunk.buffer, layout).enumerate() {
                    let Ok(b) = b else { break };
                    if let Some(s) = sections.get_mut(i) {
                        *s = unpack(&b);
                    }
                }
            }
        }
        CP::ForgetLevelChunk(p) => {
            w.biomes.remove(&(p.pos.x, p.pos.z));
        }
        _ => {}
    }
}

fn unpack(b: &golem_proto::cb::chunk::Paletted) -> [u16; 64] {
    let mut ids = [0i32; 64];
    b.unpack(&mut ids);
    ids.map(|i| i as u16)
}

/// `Level.canHaveWeather()`: `dimensionType().hasSkyLight() && !hasCeiling() && dimension() != END`.
/// APPROX: decided by the dimension key (the overworld and custom dimensions have weather, the
/// vanilla nether has a ceiling, the end is excluded), not by the dimension type's flags.
fn can_have_weather(c: &Client) -> bool {
    !matches!(c.interact.dimension.as_str(), "minecraft:the_nether" | "minecraft:the_end")
}

/// `Level.isRaining()`: `canHaveWeather() && getRainLevel(1.0F) > 0.2`
pub fn is_raining(c: &Client) -> bool {
    can_have_weather(c) && c.interact.weather.rain_level(1.0) as f64 > 0.2
}

/// `Entity.isInRain()` of the local player: `isRainingAt(blockPosition())` or at the top of the
/// bounding box (`BlockPos.containing(pos.getX(), getBoundingBox().maxY, pos.getZ())`).
pub fn local_player_is_in_rain(c: &Client) -> bool {
    let Some(pl) = c.play.as_ref() else { return false };
    let p = pl.player.position();
    let pos = BlockPos::containing(p.x, p.y, p.z);
    let top = BlockPos::containing(pos.x as f64, pl.player.get_bounding_box().max_y, pos.z as f64);
    is_raining_at(c, pos) || is_raining_at(c, top)
}

/// `Level.isRainingAt(pos)`: `precipitationAt(pos) == RAIN`
pub fn is_raining_at(c: &Client, pos: BlockPos) -> bool {
    if !is_raining(c) {
        return false;
    }
    // canSeeSky(pos): getBrightness(SKY, pos) >= 15
    if c.interact.light.sky(pos) < 15 {
        return false;
    }
    if motion_blocking_height(c, pos.x, pos.z) > pos.y {
        return false;
    }
    let Some(biome) = biome_at(c, pos) else { return false };
    precipitation_is_rain(c.v, biome, pos, c.interact.weather.sea_level)
}

/// `Level.getHeightmapPos(MOTION_BLOCKING, pos).getY()` = `Level.getHeight(MOTION_BLOCKING, x, z)`:
/// one above the highest block that `blocksMotion()` or holds a fluid; the level's min y for an
/// unloaded chunk or an empty column.
fn motion_blocking_height(c: &Client, x: i32, z: i32) -> i32 {
    let Some(pl) = c.play.as_ref() else { return i32::MIN };
    let level = &pl.level;
    if !(-30_000_000..30_000_000).contains(&x) || !(-30_000_000..30_000_000).contains(&z) {
        // outside the world's horizontal limits: getSeaLevel() + 1
        return c.interact.weather.sea_level + 1;
    }
    if !level.has_chunk(x >> 4, z >> 4) {
        return level.min_y;
    }
    let Some(lv) = super::blocks::Lv::new(c) else { return level.min_y };
    // MOTION_BLOCKING: `blocksMotion() || !getFluidState().isEmpty()`; 26.3 replaced
    // `blocksMotion()` by the block tag `blocks_motion_in_heightmap`
    let blocks_motion = |state: u16| {
        if c.v >= Version::V26_3 {
            lv.in_tag(state, "minecraft:blocks_motion_in_heightmap")
        } else {
            lv.t.flags(state).blocks_motion()
        }
    };
    let mut y = level.min_y + level.height - 1;
    while y >= level.min_y {
        let state = level.get(x, y, z);
        if blocks_motion(state) || !lv.t.fluid(state).is_empty() {
            return y + 1;
        }
        y -= 1;
    }
    level.min_y
}

/// `ClientLevel.getBiome(pos)` = `BiomeManager.getBiome(pos)` → `getNoiseBiome(quart x, y, z)`:
/// the biome's name, `minecraft:plains` for an unloaded chunk (`getUncachedNoiseBiome`).
fn biome_at(c: &Client, pos: BlockPos) -> Option<&str> {
    let seed = c.interact.weather.biome_zoom_seed;
    let abs_x = pos.x - 2;
    let abs_y = pos.y - 2;
    let abs_z = pos.z - 2;
    let parent_x = abs_x >> 2;
    let parent_y = abs_y >> 2;
    let parent_z = abs_z >> 2;
    let fract_x = (abs_x & 3) as f64 / 4.0;
    let fract_y = (abs_y & 3) as f64 / 4.0;
    let fract_z = (abs_z & 3) as f64 / 4.0;
    let mut min_i = 0;
    let mut min_fiddled_distance = f64::INFINITY;
    for i in 0..8 {
        let x_even = i & 4 == 0;
        let y_even = i & 2 == 0;
        let z_even = i & 1 == 0;
        let corner_x = if x_even { parent_x } else { parent_x + 1 };
        let corner_y = if y_even { parent_y } else { parent_y + 1 };
        let corner_z = if z_even { parent_z } else { parent_z + 1 };
        let distance_x = if x_even { fract_x } else { fract_x - 1.0 };
        let distance_y = if y_even { fract_y } else { fract_y - 1.0 };
        let distance_z = if z_even { fract_z } else { fract_z - 1.0 };
        let next = fiddled_distance(seed, corner_x, corner_y, corner_z, distance_x, distance_y, distance_z);
        if min_fiddled_distance > next {
            min_i = i;
            min_fiddled_distance = next;
        }
    }
    let biome_x = if min_i & 4 == 0 { parent_x } else { parent_x + 1 };
    let biome_y = if min_i & 2 == 0 { parent_y } else { parent_y + 1 };
    let biome_z = if min_i & 1 == 0 { parent_z } else { parent_z + 1 };
    let id = noise_biome(c, biome_x, biome_y, biome_z);
    match id {
        Some(id) => c.registries.name_of("worldgen/biome", id as u32),
        None => Some("minecraft:plains"),
    }
}

/// `ChunkAccess.getNoiseBiome(quartX, quartY, quartZ)` of a loaded chunk (None: not loaded).
fn noise_biome(c: &Client, quart_x: i32, quart_y: i32, quart_z: i32) -> Option<u16> {
    let pl = c.play.as_ref()?;
    let sections = c.interact.weather.biomes.get(&(quart_x >> 2, quart_z >> 2))?;
    let quart_min_y = pl.level.min_y >> 2;
    let quart_max_y = quart_min_y + (pl.level.height >> 2) - 1;
    let clamped_quart_y = quart_y.clamp(quart_min_y, quart_max_y);
    let section_index = ((clamped_quart_y << 2) - pl.level.min_y) >> 4;
    let s = sections.get(section_index as usize)?;
    Some(s[(((clamped_quart_y & 3) << 4) | ((quart_z & 3) << 2) | (quart_x & 3)) as usize])
}

/// `LinearCongruentialGenerator.next(rval, c)`
fn lcg_next(rval: i64, c: i64) -> i64 {
    rval.wrapping_mul(rval.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407)).wrapping_add(c)
}

/// `BiomeManager.getFiddledDistance`
fn fiddled_distance(seed: i64, x: i32, y: i32, z: i32, distance_x: f64, distance_y: f64, distance_z: f64) -> f64 {
    let mut rval = seed;
    rval = lcg_next(rval, x as i64);
    rval = lcg_next(rval, y as i64);
    rval = lcg_next(rval, z as i64);
    rval = lcg_next(rval, x as i64);
    rval = lcg_next(rval, y as i64);
    rval = lcg_next(rval, z as i64);
    let fiddle_x = fiddle(rval);
    rval = lcg_next(rval, seed);
    let fiddle_y = fiddle(rval);
    rval = lcg_next(rval, seed);
    let fiddle_z = fiddle(rval);
    mth::square(distance_z + fiddle_z) + mth::square(distance_y + fiddle_y) + mth::square(distance_x + fiddle_x)
}

/// `BiomeManager.getFiddle`
fn fiddle(rval: i64) -> f64 {
    let uniform = (rval >> 24).rem_euclid(1024) as f64 / 1024.0;
    (uniform - 0.5) * 0.9
}

struct Climate {
    has_precipitation: bool,
    temperature: f32,
    frozen: bool,
}

fn climates(v: Version) -> &'static HashMap<&'static str, Climate> {
    static TABLES: [OnceLock<HashMap<&'static str, Climate>>; 3] = [OnceLock::new(), OnceLock::new(), OnceLock::new()];
    let (i, text) = match v {
        Version::V26_1 => (0, include_str!("../../data/biome_climate_26.1.2.txt")),
        Version::V26_2 => (1, include_str!("../../data/biome_climate_26.2.txt")),
        _ => (2, include_str!("../../data/biome_climate_26.3.txt")),
    };
    TABLES[i].get_or_init(|| {
        text.lines()
            .filter_map(|l| {
                let mut f = l.split(' ');
                let name = f.next()?;
                let has_precipitation = f.next()? == "1";
                // the codec reads a double and narrows it to float
                let temperature = f.next()?.parse::<f64>().ok()? as f32;
                let frozen = f.next()? == "frozen";
                Some((name, Climate { has_precipitation, temperature, frozen }))
            })
            .collect()
    })
}

/// `Biome.getPrecipitationAt(pos, seaLevel) == RAIN`: `hasPrecipitation() && warmEnoughToRain`
/// (`getTemperature(pos, seaLevel) >= 0.15F`). An unknown (non-vanilla) biome has no rain.
fn precipitation_is_rain(v: Version, biome: &str, pos: BlockPos, sea_level: i32) -> bool {
    let Some(climate) = climates(v).get(biome) else { return false };
    if !climate.has_precipitation {
        return false;
    }
    height_adjusted_temperature(v, climate, pos, sea_level) >= 0.15f32
}

/// `Biome.getHeightAdjustedTemperature(pos, seaLevel)` (what `getTemperature` caches)
fn height_adjusted_temperature(ver: Version, climate: &Climate, pos: BlockPos, sea_level: i32) -> f32 {
    let adjusted = if climate.frozen { frozen_modify_temperature(ver, pos, climate.temperature) } else { climate.temperature };
    let snow_level = sea_level + 17;
    if pos.y > snow_level {
        let (x, z) = ((pos.x as f32 / 8.0f32) as f64, (pos.z as f32 / 8.0f32) as f64);
        let v = if ver >= Version::V26_3 {
            // TEMPERATURE_NOISE.get(x / 8F, z / 8F) * 8.0F (a float SimplexNoise)
            noise::temperature().get_value(x, z) as f32 * 8.0f32
        } else {
            (noise::temperature().get_value(x, z) * 8.0) as f32
        };
        adjusted - (v + pos.y as f32 - snow_level as f32) * 0.05f32 / 40.0f32
    } else {
        adjusted
    }
}

/// `FROZEN_TEMPERATURE_NOISE` at (x, z): before 26.3 the double `PerlinSimplexNoise.getValue`;
/// 26.3 a float `NoiseStack` of the same three simplex layers (frequencies 1, 0.5, 0.25,
/// amplitudes 1/7, 2/7, 4/7 as floats).
fn frozen_noise(ver: Version, x: f64, z: f64) -> f64 {
    if ver >= Version::V26_3 {
        noise::frozen_temperature().get_stack_f32(x, z, &[(1.0, 0.14285715f32), (0.5, 0.2857143f32), (0.25, 0.5714286f32)]) as f64
    } else {
        noise::frozen_temperature().get_value(x, z)
    }
}

/// `BIOME_INFO_NOISE` at (x, z) (26.3: the float `SimplexNoise.get`).
fn biome_info_noise(ver: Version, x: f64, z: f64) -> f64 {
    let v = noise::biome_info().get_value(x, z);
    if ver >= Version::V26_3 {
        v as f32 as f64
    } else {
        v
    }
}

/// `Biome.TemperatureModifier.FROZEN.modifyTemperature(pos, baseTemperature)`
fn frozen_modify_temperature(ver: Version, pos: BlockPos, base_temperature: f32) -> f32 {
    let ground_value_large_variation = if ver >= Version::V26_3 {
        // get(...) * 7.0F in float
        (frozen_noise(ver, pos.x as f64 * 0.05, pos.z as f64 * 0.05) as f32 * 7.0f32) as f64
    } else {
        frozen_noise(ver, pos.x as f64 * 0.05, pos.z as f64 * 0.05) * 7.0
    };
    let ground_value_edge_variation = biome_info_noise(ver, pos.x as f64 * 0.2, pos.z as f64 * 0.2);
    let ice_patches = ground_value_large_variation + ground_value_edge_variation;
    if ice_patches < 0.3 {
        let ground_value_small_variation = biome_info_noise(ver, pos.x as f64 * 0.09, pos.z as f64 * 0.09);
        if ground_value_small_variation < 0.8 {
            return 0.2f32;
        }
    }
    base_temperature
}

/// `Biome.TEMPERATURE_NOISE`, `FROZEN_TEMPERATURE_NOISE`, `BIOME_INFO_NOISE`:
/// `PerlinSimplexNoise(new WorldgenRandom(new LegacyRandomSource(seed)), octaves)`.
mod noise {
    use std::sync::OnceLock;

    /// `LegacyRandomSource` behind a `WorldgenRandom` (which only forwards `next(bits)`), with
    /// `BitRandomSource.nextInt(bound)` / `nextDouble()`.
    struct Legacy {
        seed: i64,
    }

    impl Legacy {
        fn new(seed: i64) -> Self {
            Legacy { seed: (seed ^ 25214903917) & 281474976710655 }
        }
        fn next(&mut self, bits: u32) -> i32 {
            self.seed = self.seed.wrapping_mul(25214903917).wrapping_add(11) & 281474976710655;
            (self.seed >> (48 - bits)) as i32
        }
        fn next_int(&mut self, bound: i32) -> i32 {
            if bound & (bound - 1) == 0 {
                return ((bound as i64 * self.next(31) as i64) >> 31) as i32;
            }
            loop {
                let sample = self.next(31);
                let modulo = sample % bound;
                if sample.wrapping_sub(modulo).wrapping_add(bound - 1) >= 0 {
                    return modulo;
                }
            }
        }
        fn next_double(&mut self) -> f64 {
            let upper = self.next(26);
            let lower = self.next(27);
            let combined = ((upper as i64) << 27) + lower as i64;
            combined as f64 * (1.110223E-16f32 as f64)
        }
    }

    /// `SimplexNoise` (the 2D `getValue`)
    struct Simplex {
        p: [i32; 512],
    }

    const GRADIENT: [[i32; 3]; 16] = [
        [1, 1, 0],
        [-1, 1, 0],
        [1, -1, 0],
        [-1, -1, 0],
        [1, 0, 1],
        [-1, 0, 1],
        [1, 0, -1],
        [-1, 0, -1],
        [0, 1, 1],
        [0, -1, 1],
        [0, 1, -1],
        [0, -1, -1],
        [1, 1, 0],
        [0, -1, 1],
        [-1, 1, 0],
        [0, -1, -1],
    ];

    impl Simplex {
        fn new(random: &mut Legacy) -> Self {
            // xo, yo, zo
            random.next_double();
            random.next_double();
            random.next_double();
            let mut p = [0i32; 512];
            for (i, v) in p.iter_mut().enumerate().take(256) {
                *v = i as i32;
            }
            for ix in 0..256 {
                let offset = random.next_int(256 - ix as i32) as usize;
                p.swap(ix, offset + ix);
            }
            Simplex { p }
        }
        fn p(&self, x: i32) -> i32 {
            self.p[(x & 0xFF) as usize]
        }
        fn corner_noise_3d(index: i32, x: f64, y: f64, z: f64, base: f64) -> f64 {
            let mut t0 = base - x * x - y * y - z * z;
            if t0 < 0.0 {
                0.0
            } else {
                t0 *= t0;
                let g = GRADIENT[index as usize];
                t0 * t0 * (g[0] as f64 * x + g[1] as f64 * y + g[2] as f64 * z)
            }
        }
        fn get_value(&self, xin: f64, yin: f64) -> f64 {
            let sqrt_3 = 3.0f64.sqrt();
            let f2 = 0.5 * (sqrt_3 - 1.0);
            let g2 = (3.0 - sqrt_3) / 6.0;
            let s = (xin + yin) * f2;
            let i = golem_math::mth::floor(xin + s);
            let j = golem_math::mth::floor(yin + s);
            let t = (i + j) as f64 * g2;
            let x0 = xin - (i as f64 - t);
            let y0 = yin - (j as f64 - t);
            let (i1, j1) = if x0 > y0 { (1, 0) } else { (0, 1) };
            let x1 = x0 - i1 as f64 + g2;
            let y1 = y0 - j1 as f64 + g2;
            let x2 = x0 - 1.0 + 2.0 * g2;
            let y2 = y0 - 1.0 + 2.0 * g2;
            let ii = i & 0xFF;
            let jj = j & 0xFF;
            let gi0 = self.p(ii + self.p(jj)) % 12;
            let gi1 = self.p(ii + i1 + self.p(jj + j1)) % 12;
            let gi2 = self.p(ii + 1 + self.p(jj + 1)) % 12;
            let n0 = Self::corner_noise_3d(gi0, x0, y0, 0.0, 0.5);
            let n1 = Self::corner_noise_3d(gi1, x1, y1, 0.0, 0.5);
            let n2 = Self::corner_noise_3d(gi2, x2, y2, 0.0, 0.5);
            70.0 * (n0 + n1 + n2)
        }
    }

    /// `PerlinSimplexNoise` for octave sets ending at 0 (no high-frequency octaves): the zero
    /// octave first, then octaves -1, -2, ... from the same random.
    pub struct PerlinSimplex {
        levels: Vec<Option<Simplex>>,
        highest_freq_input_factor: f64,
        highest_freq_value_factor: f64,
    }

    impl PerlinSimplex {
        fn new(seed: i64, octaves: &[i32]) -> Self {
            let mut random = Legacy::new(seed);
            let low_freq_octaves = -octaves[0];
            let high_freq_octaves = *octaves.last().unwrap();
            assert_eq!(high_freq_octaves, 0);
            let n = (low_freq_octaves + high_freq_octaves + 1) as usize;
            let zero_octave = Simplex::new(&mut random);
            let zero_octave_index = high_freq_octaves as usize;
            let mut levels: Vec<Option<Simplex>> = (0..n).map(|_| None).collect();
            if octaves.contains(&0) {
                levels[zero_octave_index] = Some(zero_octave);
            }
            for (i, level) in levels.iter_mut().enumerate().skip(zero_octave_index + 1) {
                if octaves.contains(&(zero_octave_index as i32 - i as i32)) {
                    *level = Some(Simplex::new(&mut random));
                } else {
                    // random.consumeCount(262)
                    for _ in 0..262 {
                        random.next(32);
                    }
                }
            }
            PerlinSimplex {
                levels,
                highest_freq_input_factor: 2.0f64.powi(high_freq_octaves),
                highest_freq_value_factor: 1.0 / (2.0f64.powi(n as i32) - 1.0),
            }
        }

        /// 26.3 `NoiseStack.get(x, y)` over these levels as float `SimplexNoise`s:
        /// `value += amplitude * noise.get(x * frequency, y * frequency)` in float.
        pub fn get_stack_f32(&self, x: f64, y: f64, layers: &[(f64, f32)]) -> f32 {
            let mut value = 0.0f32;
            for (level, &(frequency, amplitude)) in self.levels.iter().zip(layers) {
                if let Some(l) = level {
                    value += amplitude * l.get_value(x * frequency, y * frequency) as f32;
                }
            }
            value
        }

        /// `getValue(x, y, false)`
        pub fn get_value(&self, x: f64, y: f64) -> f64 {
            let mut value = 0.0;
            let mut factor = self.highest_freq_input_factor;
            let mut value_factor = self.highest_freq_value_factor;
            for level in &self.levels {
                if let Some(l) = level {
                    value += l.get_value(x * factor, y * factor) * value_factor;
                }
                factor /= 2.0;
                value_factor *= 2.0;
            }
            value
        }
    }

    pub fn temperature() -> &'static PerlinSimplex {
        static N: OnceLock<PerlinSimplex> = OnceLock::new();
        N.get_or_init(|| PerlinSimplex::new(1234, &[0]))
    }
    pub fn frozen_temperature() -> &'static PerlinSimplex {
        static N: OnceLock<PerlinSimplex> = OnceLock::new();
        N.get_or_init(|| PerlinSimplex::new(3456, &[-2, -1, 0]))
    }
    pub fn biome_info() -> &'static PerlinSimplex {
        static N: OnceLock<PerlinSimplex> = OnceLock::new();
        N.get_or_init(|| PerlinSimplex::new(2345, &[0]))
    }
}

#[cfg(test)]
mod tests {
    /// Values of the real `PerlinSimplexNoise` (26.2 jar) at the inputs `Biome` uses: TEMPERATURE
    /// (x / 8F, z / 8F), FROZEN_TEMPERATURE (x * 0.05, z * 0.05), BIOME_INFO (x * 0.2, z * 0.2) and
    /// (x * 0.09, z * 0.09), as raw double bits.
    #[test]
    fn noise_matches_java() {
        let cases: [(i32, i32, [u64; 4]); 8] = [
            (0, 0, [0, 0, 0, 0]),
            (1, 2, [0xbfeb6c41682e29d6, 0x3fbe81eae17cb925, 0xbfac67e1f79cac1e, 0x3fd1c168003ed565]),
            (-7, 13, [0x3fda5818c8c44d4a, 0x3f9b442104f63fa0, 0x3fb928fd61bfd204, 0x3fb356f38b43b4c9]),
            (100, -250, [0xbfe4c2dbdf7e88c4, 0x3fad9ee33e536d78, 0xbfa8d4a28c04d512, 0x3fb9b0c8079af88f]),
            (-1000, 3333, [0xbfb76c3480a8000d, 0xbfd1d4719aee45d5, 0xbfd023a50956cd7f, 0xbfbd17bed2fc27b4]),
            (12345, -54321, [0xbfd64b598d9bb131, 0x3fd957b8a54f5c49, 0xbfdd72c14e73b365, 0x3fec003db53e896d]),
            (29999, 7, [0xbfdcafc8a9f65741, 0xbfb760fab8160a4a, 0xbfe5abd62be77bc0, 0xbf9c7a8d83c9fb39]),
            (-3, -3, [0xbfe7db60d9b26982, 0xbfcf553997d42a3a, 0xbfb928fd61bfd24a, 0xbfb89529b7fea7dc]),
        ];
        for (x, z, want) in cases {
            let got = [
                super::noise::temperature().get_value((x as f32 / 8.0f32) as f64, (z as f32 / 8.0f32) as f64),
                super::noise::frozen_temperature().get_value(x as f64 * 0.05, z as f64 * 0.05),
                super::noise::biome_info().get_value(x as f64 * 0.2, z as f64 * 0.2),
                super::noise::biome_info().get_value(x as f64 * 0.09, z as f64 * 0.09),
            ];
            assert_eq!(got.map(f64::to_bits), want, "at ({x}, {z})");
        }
    }

    /// 26.3: `TEMPERATURE_NOISE.get(x / 8F, z / 8F) * 8F`, `FROZEN_TEMPERATURE_NOISE.get(x * 0.05,
    /// z * 0.05) * 7F` (a float `NoiseStack`), `BIOME_INFO_NOISE.get` at x * 0.2 and x * 0.09,
    /// as raw float bits from the 26.3 jar.
    #[test]
    fn noise_matches_java_26_3() {
        use golem_proto::Version;
        let cases: [(i32, i32, [u32; 4]); 8] = [
            (0, 0, [0, 0, 0, 0]),
            (1, 2, [0xc0db620b, 0x3f558d6d, 0xbd633f10, 0x3e8e0b40]),
            (-7, 13, [0x4052c0c6, 0x3e3edcea, 0x3dc947eb, 0x3d9ab79c]),
            (100, -250, [0xc0a616df, 0x3ecf5835, 0xbd46a514, 0x3dcd8640]),
            (-1000, 3333, [0xbf3b61a4, 0xbff99e37, 0xbe811d28, 0xbde8bdf7]),
            (12345, -54321, [0xc0325acc, 0x4031660d, 0xbeeb960a, 0x3f6001ee]),
            (29999, 7, [0xc0657e45, 0xbf23a6dd, 0xbf2d5eb1, 0xbce3d46c]),
            (-3, -3, [0xc0bedb07, 0xbfdb5494, 0xbdc947eb, 0xbdc4a94e]),
        ];
        for (x, z, want) in cases {
            let got = [
                super::noise::temperature().get_value((x as f32 / 8.0f32) as f64, (z as f32 / 8.0f32) as f64) as f32 * 8.0f32,
                super::frozen_noise(Version::V26_3, x as f64 * 0.05, z as f64 * 0.05) as f32 * 7.0f32,
                super::biome_info_noise(Version::V26_3, x as f64 * 0.2, z as f64 * 0.2) as f32,
                super::biome_info_noise(Version::V26_3, x as f64 * 0.09, z as f64 * 0.09) as f32,
            ];
            assert_eq!(got.map(f32::to_bits), want, "at ({x}, {z})");
        }
    }
}
