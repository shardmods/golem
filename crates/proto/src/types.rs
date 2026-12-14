//! Nested value types shared by packets in both directions.

use crate::codec::*;
use crate::{en, pk};
use golem::nbt::Tag;
use golem::version::Version;
use golem::wire::{BlockPos, Rd, Res, Wr};

/// A text component as sent on the network (NBT; decode with `golem-item`'s text helpers).
pub type Component = Tag;
/// `Identifier` / `ResourceKey` in string form (`namespace:path`).
pub type Ident = String;
/// `Instant` as epoch milliseconds.
pub type Instant = i64;

pk!(
    /// `Vec3.STREAM_CODEC`: three doubles.
    Vec3 { x: f64, y: f64, z: f64 }
);
impl Vec3 {
    pub const ZERO: Vec3 = Vec3 { x: 0.0, y: 0.0, z: 0.0 };
    pub fn new(x: f64, y: f64, z: f64) -> Self {
        Vec3 { x, y, z }
    }
}

/// `Vec3.LP_STREAM_CODEC` (`LpVec3`): 15 bits per axis, shared scale. Lossy.
pub struct LpVec3;
impl LpVec3 {
    const MAX_Q: f64 = 32766.0;
    const ABS_MAX: f64 = 1.7179869183E10;
    const ABS_MIN: f64 = 3.051944088384301E-5;
    #[inline]
    fn unpack(v: u64) -> f64 {
        ((v & 32767) as f64).min(Self::MAX_Q) * 2.0 / Self::MAX_Q - 1.0
    }
    #[inline]
    fn pack(v: f64) -> u64 {
        // Java Math.round: floor(x + 0.5).
        ((v * 0.5 + 0.5) * Self::MAX_Q + 0.5).floor() as i64 as u64
    }
    #[inline]
    fn sanitize(v: f64) -> f64 {
        if v.is_nan() {
            0.0
        } else {
            v.clamp(-Self::ABS_MAX, Self::ABS_MAX)
        }
    }
}
impl C for LpVec3 {
    type T = Vec3;
    fn dec(r: &mut Rd, _v: Version) -> Res<Vec3> {
        let lowest = r.u8()? as u64;
        if lowest == 0 {
            return Ok(Vec3::ZERO);
        }
        let middle = r.u8()? as u64;
        let highest = r.u32()? as u64;
        let buffer = highest << 16 | middle << 8 | lowest;
        let mut scale = lowest & 3;
        if lowest & 4 != 0 {
            scale |= (r.varint()? as u32 as u64) << 2;
        }
        let s = scale as f64;
        Ok(Vec3 { x: Self::unpack(buffer >> 3) * s, y: Self::unpack(buffer >> 18) * s, z: Self::unpack(buffer >> 33) * s })
    }
    fn enc(t: &Vec3, w: &mut Wr, _v: Version) {
        let (x, y, z) = (Self::sanitize(t.x), Self::sanitize(t.y), Self::sanitize(t.z));
        let len = x.abs().max(y.abs().max(z.abs()));
        if len < Self::ABS_MIN {
            w.u8(0);
            return;
        }
        let scale = len.ceil() as i64 as u64;
        let partial = (scale & 3) != scale;
        let markers = if partial { scale & 3 | 4 } else { scale };
        let s = scale as f64;
        let buffer = markers | Self::pack(x / s) << 3 | Self::pack(y / s) << 18 | Self::pack(z / s) << 33;
        w.u8(buffer as u8);
        w.u8((buffer >> 8) as u8);
        w.i32((buffer >> 16) as u32 as i32);
        if partial {
            w.varint((scale >> 2) as u32 as i32);
        }
    }
}

pk!(Vec3i { x: VarInt, y: VarInt, z: VarInt });
pk!(Vec3f { x: f32, y: f32, z: f32 });
pk!(Quaternion { x: f32, y: f32, z: f32, w: f32 });

/// `ChunkPos` packed in a long: x in the low 32 bits, z in the high 32.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ChunkPos {
    pub x: i32,
    pub z: i32,
}
impl C for ChunkPos {
    type T = ChunkPos;
    fn dec(r: &mut Rd, _v: Version) -> Res<ChunkPos> {
        let l = r.i64()?;
        Ok(ChunkPos { x: l as i32, z: (l >> 32) as i32 })
    }
    fn enc(t: &ChunkPos, w: &mut Wr, _v: Version) {
        w.i64((t.x as i64 & 0xFFFF_FFFF) | ((t.z as i64 & 0xFFFF_FFFF) << 32))
    }
}

/// `SectionPos` packed in a long: x:22 | z:22 | y:20.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SectionPos {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}
impl C for SectionPos {
    type T = SectionPos;
    fn dec(r: &mut Rd, _v: Version) -> Res<SectionPos> {
        let l = r.i64()?;
        Ok(SectionPos { x: (l >> 42) as i32, y: (l << 44 >> 44) as i32, z: (l << 22 >> 42) as i32 })
    }
    fn enc(t: &SectionPos, w: &mut Wr, _v: Version) {
        w.i64(((t.x as i64 & 0x3F_FFFF) << 42) | (t.y as i64 & 0xF_FFFF) | ((t.z as i64 & 0x3F_FFFF) << 20))
    }
}

pk!(GlobalPos { dimension: String, pos: BlockPos });

en!(Hand { MainHand = 0, OffHand = 1 });
en!(Direction { Down = 0, Up = 1, North = 2, South = 3, West = 4, East = 5 });
en!(Difficulty { Peaceful = 0, Easy = 1, Normal = 2, Hard = 3 });
en!(GameMode { Survival = 0, Creative = 1, Adventure = 2, Spectator = 3 });
en!(HumanoidArm { Left = 0, Right = 1 });
en!(ChatVisibility { Full = 0, System = 1, Hidden = 2 });
en!(ParticleStatus { All = 0, Decreased = 1, Minimal = 2 });
en!(Rotation { None = 0, Clockwise90 = 1, Clockwise180 = 2, Counterclockwise90 = 3 });
en!(Mirror { None = 0, LeftRight = 1, FrontBack = 2 });
en!(SoundSource {
    Master = 0, Music = 1, Records = 2, Weather = 3, Blocks = 4, Hostile = 5,
    Neutral = 6, Players = 7, Ambient = 8, Voice = 9, Ui = 10,
});
en!(EquipmentSlot { MainHand = 0, OffHand = 1, Feet = 2, Legs = 3, Chest = 4, Head = 5, Body = 6, Saddle = 7 });
en!(TeamColor {
    Black = 0, DarkBlue = 1, DarkGreen = 2, DarkAqua = 3, DarkRed = 4, DarkPurple = 5, Gold = 6, Gray = 7,
    DarkGray = 8, Blue = 9, Green = 10, Aqua = 11, Red = 12, LightPurple = 13, Yellow = 14, White = 15,
});

/// `GameType.byId(readByte())`: one signed byte (26.1/26.2 spawn info).
pub struct GameModeByte;
impl C for GameModeByte {
    type T = GameMode;
    fn dec(r: &mut Rd, _v: Version) -> Res<GameMode> {
        // GameType.byId falls back to SURVIVAL for unknown ids.
        Ok(GameMode::from_id(r.i8()? as i32).unwrap_or(GameMode::Survival))
    }
    fn enc(t: &GameMode, w: &mut Wr, _v: Version) {
        w.i8(*t as i8)
    }
}

pk!(
    /// One entry of `GAME_PROFILE_PROPERTIES`.
    ProfileProperty { name: String, value: String, signature: Opt<String> }
);
pk!(
    /// `ByteBufCodecs.GAME_PROFILE`.
    GameProfile { id: Uuid, name: String, properties: List<ProfileProperty> }
);

/// A 256-byte chat signature.
#[derive(Clone, PartialEq, Eq)]
pub struct MessageSignature(pub Box<[u8; 256]>);
impl std::fmt::Debug for MessageSignature {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Sig({:02x}{:02x}{:02x}{:02x}..)", self.0[0], self.0[1], self.0[2], self.0[3])
    }
}
impl C for MessageSignature {
    type T = MessageSignature;
    fn dec(r: &mut Rd, _v: Version) -> Res<Self> {
        let mut a = Box::new([0u8; 256]);
        a.copy_from_slice(r.take(256)?);
        Ok(MessageSignature(a))
    }
    fn enc(t: &Self, w: &mut Wr, _v: Version) {
        w.raw(&t.0[..])
    }
}

/// `MessageSignature.Packed`: a cache index, or the full signature.
#[derive(Clone, Debug, PartialEq)]
pub enum PackedSignature {
    Id(i32),
    Full(MessageSignature),
}
impl C for PackedSignature {
    type T = PackedSignature;
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        let id = r.varint()? - 1;
        if id == -1 {
            Ok(PackedSignature::Full(MessageSignature::dec(r, v)?))
        } else {
            Ok(PackedSignature::Id(id))
        }
    }
    fn enc(t: &Self, w: &mut Wr, v: Version) {
        match t {
            PackedSignature::Id(id) => w.varint(id + 1),
            PackedSignature::Full(s) => {
                w.varint(0);
                MessageSignature::enc(s, w, v)
            }
        }
    }
}

pk!(
    /// `LastSeenMessages.Update`: `acknowledged` is a 20-bit fixed bitset (3 bytes, LSB first).
    LastSeenUpdate { offset: VarInt, acknowledged: Fixed<3>, checksum: i8 }
);
pk!(ArgumentSignature { name: String, signature: MessageSignature });
pk!(
    /// `RemoteChatSession.Data` with the `ProfilePublicKey.Data` flattened in.
    ChatSessionData {
        session_id: Uuid,
        expires_at: i64,
        /// X.509-encoded RSA public key.
        public_key: Bytes,
        key_signature: Bytes,
    }
);
pk!(
    /// `SignedMessageBody.Packed`.
    PackedMessageBody { content: String, timestamp: i64, salt: i64, last_seen: List<PackedSignature> }
);

/// `FilterMask`.
#[derive(Clone, Debug, PartialEq)]
pub enum FilterMask {
    PassThrough,
    FullyFiltered,
    PartiallyFiltered(Vec<u64>),
}
impl C for FilterMask {
    type T = FilterMask;
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        Ok(match r.varint()? {
            0 => FilterMask::PassThrough,
            1 => FilterMask::FullyFiltered,
            2 => FilterMask::PartiallyFiltered(BitSetV::dec(r, v)?),
            _ => return bad("bad filter mask type"),
        })
    }
    fn enc(t: &Self, w: &mut Wr, v: Version) {
        match t {
            FilterMask::PassThrough => w.varint(0),
            FilterMask::FullyFiltered => w.varint(1),
            FilterMask::PartiallyFiltered(m) => {
                w.varint(2);
                BitSetV::enc(m, w, v)
            }
        }
    }
}

pk!(
    /// `ClientInformation` (the client's options as told to the server).
    ClientInformation {
        language: String,
        view_distance: i8,
        chat_visibility: ChatVisibility,
        chat_colors: bool,
        model_customisation: u8,
        main_hand: HumanoidArm,
        text_filtering_enabled: bool,
        allows_listing: bool,
        particle_status: ParticleStatus,
    }
);
pk!(KnownPack { namespace: String, id: String, version: String });

/// `BlockHitResult` as written by `writeBlockHitResult`: the hit location is sent as a
/// float offset from the block position.
#[derive(Clone, Debug, PartialEq)]
pub struct BlockHit {
    pub pos: BlockPos,
    pub direction: Direction,
    pub cursor: [f32; 3],
    pub inside: bool,
    pub world_border_hit: bool,
}
impl BlockHit {
    /// Build from an absolute hit location exactly like vanilla does
    /// (`(float)(location - blockPos)`, computed in doubles).
    pub fn from_location(pos: BlockPos, direction: Direction, loc: [f64; 3], inside: bool, world_border_hit: bool) -> Self {
        BlockHit {
            pos,
            direction,
            cursor: [(loc[0] - pos.x as f64) as f32, (loc[1] - pos.y as f64) as f32, (loc[2] - pos.z as f64) as f32],
            inside,
            world_border_hit,
        }
    }
}
impl C for BlockHit {
    type T = BlockHit;
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        Ok(BlockHit {
            pos: r.block_pos()?,
            direction: Direction::dec(r, v)?,
            cursor: [r.f32()?, r.f32()?, r.f32()?],
            inside: r.bool()?,
            world_border_hit: r.bool()?,
        })
    }
    fn enc(t: &Self, w: &mut Wr, v: Version) {
        w.block_pos(t.pos);
        Direction::enc(&t.direction, w, v);
        for c in t.cursor {
            w.f32(c);
        }
        w.bool(t.inside);
        w.bool(t.world_border_hit);
    }
}

pk!(
    /// `PositionMoveRotation`.
    PositionMoveRotation { position: Vec3, delta_movement: Vec3, y_rot: f32, x_rot: f32 }
);

/// `Relative` flag bits (`Relative.SET_STREAM_CODEC` is one int).
pub mod relative {
    pub const X: i32 = 1 << 0;
    pub const Y: i32 = 1 << 1;
    pub const Z: i32 = 1 << 2;
    pub const Y_ROT: i32 = 1 << 3;
    pub const X_ROT: i32 = 1 << 4;
    pub const DELTA_X: i32 = 1 << 5;
    pub const DELTA_Y: i32 = 1 << 6;
    pub const DELTA_Z: i32 = 1 << 7;
    pub const ROTATE_DELTA: i32 = 1 << 8;
}

pk!(
    /// `SoundEvent.DIRECT_STREAM_CODEC`.
    SoundEventDirect { location: String, fixed_range: Opt<f32> }
);
pub type SoundEvent = Holder<SoundEventDirect>;
pub type SoundEventC = HolderC<SoundEventDirect>;

pk!(
    /// `ResolvableProfile.Partial`.
    PartialProfile { name: Opt<String>, id: Opt<Uuid>, properties: List<ProfileProperty> }
);
pk!(
    /// `PlayerSkin.Patch`.
    SkinPatch { body: Opt<String>, cape: Opt<String>, elytra: Opt<String>, slim_model: Opt<bool> }
);
pk!(
    /// `ResolvableProfile`.
    ResolvableProfile { profile: EitherC<GameProfile, PartialProfile>, skin_patch: SkinPatch }
);

pk!(
    /// `TestInstanceBlockEntity.Data`.
    TestInstanceData {
        test: Opt<String>,
        size: Vec3i,
        rotation: Rotation,
        ignore_entities: bool,
        /// 0 cleared, 1 running, 2 finished.
        status: VarInt,
        error_message: Opt<Tag>,
    }
);

/// Unpack a rotation byte to degrees (`Mth.unpackDegrees`).
#[inline]
pub fn unpack_degrees(b: i8) -> f32 {
    (b as i32 * 360) as f32 / 256.0
}
/// Pack degrees into a rotation byte (`Mth.packDegrees`).
#[inline]
pub fn pack_degrees(angle: f32) -> i8 {
    (angle * 256.0 / 360.0).floor() as i32 as i8
}
