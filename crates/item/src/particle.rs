//! `ParticleOptions` (`ParticleTypes.STREAM_CODEC`): particle type id + type-specific options.
//! Used by particle packets, entity metadata (area effect clouds) and explosion packets.

use crate::kind_gen::PositionSourceKind;
use crate::net::Wire;
pub use crate::particle_gen::{ParticleShape, PARTICLE_SHAPES};
use crate::stack::ItemStackTemplate;
use golem::version::Version;
use golem::wire::{BlockPos, Rd, Res, WireError, Wr};

/// `PositionSource`
#[derive(Clone, Debug, PartialEq)]
pub enum PositionSource {
    Block(BlockPos),
    Entity { id: i32, y_offset: f32 },
}

impl Wire for PositionSource {
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        let id = r.varint()?;
        Ok(match PositionSourceKind::from_id(v, id).ok_or(WireError::Bad("unknown position source type"))? {
            PositionSourceKind::Block => PositionSource::Block(r.block_pos()?),
            PositionSourceKind::Entity => PositionSource::Entity { id: r.varint()?, y_offset: r.f32()? },
        })
    }
    fn enc(&self, w: &mut Wr, v: Version) {
        match self {
            PositionSource::Block(p) => {
                w.varint(PositionSourceKind::Block.id(v).unwrap_or(0));
                w.block_pos(*p);
            }
            PositionSource::Entity { id, y_offset } => {
                w.varint(PositionSourceKind::Entity.id(v).unwrap_or(1));
                w.varint(*id);
                w.f32(*y_offset);
            }
        }
    }
}

/// Options of one particle, by wire shape.
#[derive(Clone, Debug, PartialEq)]
pub enum ParticleData {
    /// `SimpleParticleType`: nothing after the id.
    Simple,
    /// Global block state id.
    Block(i32),
    Geyser { water_blocks: i32 },
    GeyserBase { water_blocks: i32, burst_impulse_base: f32 },
    Power(f32),
    Dust { color: i32, scale: f32 },
    DustColorTransition { from: i32, to: i32, scale: f32 },
    Spell { color: i32, power: f32 },
    /// ARGB.
    Color(i32),
    SculkCharge { roll: f32 },
    Item(Box<ItemStackTemplate>),
    Vibration { destination: PositionSource, arrival_in_ticks: i32 },
    Trail { target: [f64; 3], color: i32, duration: i32 },
    Shriek { delay: i32 },
}

/// A particle: its type's network id in `minecraft:particle_type` and its options.
#[derive(Clone, Debug, PartialEq)]
pub struct Particle {
    pub kind: i32,
    pub data: ParticleData,
}

impl Particle {
    pub fn shape(v: Version, kind: i32) -> Option<ParticleShape> {
        PARTICLE_SHAPES[v.idx()].get(kind as u32 as usize).copied().flatten()
    }
    /// `ParticleTypes.STREAM_CODEC`
    pub fn decode(r: &mut Rd, v: Version) -> Res<Particle> {
        let kind = r.varint()?;
        Ok(Particle { kind, data: Self::decode_data(kind, r, v)? })
    }
    /// The options of a particle whose type id is already known (entity metadata style).
    pub fn decode_data(kind: i32, r: &mut Rd, v: Version) -> Res<ParticleData> {
        use ParticleShape as S;
        let shape = Self::shape(v, kind).ok_or_else(|| WireError::BadOwned(format!("unknown particle type id {kind}")))?;
        Ok(match shape {
            S::Simple => ParticleData::Simple,
            S::Block => ParticleData::Block(r.varint()?),
            S::Geyser => ParticleData::Geyser { water_blocks: r.i32()? },
            S::GeyserBase => ParticleData::GeyserBase { water_blocks: r.i32()?, burst_impulse_base: r.f32()? },
            S::Power => ParticleData::Power(r.f32()?),
            S::Dust => ParticleData::Dust { color: r.i32()?, scale: r.f32()? },
            S::DustColorTransition => ParticleData::DustColorTransition { from: r.i32()?, to: r.i32()?, scale: r.f32()? },
            S::Spell => ParticleData::Spell { color: r.i32()?, power: r.f32()? },
            S::Color => ParticleData::Color(r.i32()?),
            S::SculkCharge => ParticleData::SculkCharge { roll: r.f32()? },
            S::Item => ParticleData::Item(Box::dec(r, v)?),
            S::Vibration => ParticleData::Vibration { destination: PositionSource::dec(r, v)?, arrival_in_ticks: r.varint()? },
            S::Trail => ParticleData::Trail { target: [r.f64()?, r.f64()?, r.f64()?], color: r.i32()?, duration: r.varint()? },
            S::Shriek => ParticleData::Shriek { delay: r.varint()? },
        })
    }
    pub fn encode(&self, w: &mut Wr, v: Version) {
        w.varint(self.kind);
        self.encode_data(w, v);
    }
    pub fn encode_data(&self, w: &mut Wr, v: Version) {
        match &self.data {
            ParticleData::Simple => {}
            ParticleData::Block(s) => w.varint(*s),
            ParticleData::Geyser { water_blocks } => w.i32(*water_blocks),
            ParticleData::GeyserBase { water_blocks, burst_impulse_base } => {
                w.i32(*water_blocks);
                w.f32(*burst_impulse_base);
            }
            ParticleData::Power(p) => w.f32(*p),
            ParticleData::Dust { color, scale } => {
                w.i32(*color);
                w.f32(*scale);
            }
            ParticleData::DustColorTransition { from, to, scale } => {
                w.i32(*from);
                w.i32(*to);
                w.f32(*scale);
            }
            ParticleData::Spell { color, power } => {
                w.i32(*color);
                w.f32(*power);
            }
            ParticleData::Color(c) => w.i32(*c),
            ParticleData::SculkCharge { roll } => w.f32(*roll),
            ParticleData::Item(s) => s.enc(w, v),
            ParticleData::Vibration { destination, arrival_in_ticks } => {
                destination.enc(w, v);
                w.varint(*arrival_in_ticks);
            }
            ParticleData::Trail { target, color, duration } => {
                target.iter().for_each(|x| w.f64(*x));
                w.i32(*color);
                w.varint(*duration);
            }
            ParticleData::Shriek { delay } => w.varint(*delay),
        }
    }
}

impl Wire for Particle {
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        Particle::decode(r, v)
    }
    fn enc(&self, w: &mut Wr, v: Version) {
        self.encode(w, v)
    }
}
