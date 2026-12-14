//! `SynchedEntityData` values: every `EntityDataSerializer`, in each version's id order.

use crate::codec::*;
use crate::item::{OptStack, Particle};
use crate::pk;
use crate::types::*;
use golem::nbt::Tag;
use golem::version::Version;
use golem::wire::{BlockPos, Rd, Res, WireError, Wr};

pk!(
    /// `PaintingVariant.DIRECT_STREAM_CODEC`.
    PaintingVariantDirect { width: VarInt, height: VarInt, asset_id: String, title: Opt<Tag>, author: Opt<Tag> }
);
pk!(
    /// Ids into `villager_type` / `villager_profession`.
    VillagerData { kind: VarInt, profession: VarInt, level: VarInt }
);

macro_rules! serializers {
    ($( $(#[$m:meta])* $kind:ident($codec:ty) ),* $(,)?) => {
        /// The serializer of a metadata value (`EntityDataSerializers`).
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Serializer { $($kind),* }

        /// One synched value. Registry-backed values are raw registry ids.
        #[derive(Clone, Debug, PartialEq)]
        pub enum EntityData { $($(#[$m])* $kind(<$codec as C>::T)),* }

        impl EntityData {
            pub fn serializer(&self) -> Serializer {
                match self { $(EntityData::$kind(_) => Serializer::$kind),* }
            }
            fn dec(s: Serializer, r: &mut Rd, v: Version) -> Res<Self> {
                Ok(match s { $(Serializer::$kind => EntityData::$kind(<$codec as C>::dec(r, v)?)),* })
            }
            fn enc(&self, w: &mut Wr, v: Version) {
                match self { $(EntityData::$kind(x) => <$codec as C>::enc(x, w, v)),* }
            }
        }
    };
}

serializers!(
    Byte(i8),
    Int(VarInt),
    Long(VarLong),
    Float(f32),
    String(String),
    Component(Tag),
    OptionalComponent(Opt<Tag>),
    ItemStack(OptStack),
    Boolean(bool),
    /// x, y, z degrees.
    Rotations(Vec3f),
    BlockPos(BlockPos),
    OptionalBlockPos(Opt<BlockPos>),
    Direction(Direction),
    /// UUID of a living entity.
    OptionalLivingEntityReference(Opt<Uuid>),
    /// Block state id.
    BlockState(VarInt),
    /// Block state id, `None` for 0 (air cannot be expressed).
    OptionalBlockState(OptBlockState),
    Particle(Particle),
    Particles(List<Particle>),
    VillagerData(VillagerData),
    OptionalUnsignedInt(OptVarInt),
    Pose(VarInt),
    CatVariant(VarInt),
    CatSoundVariant(VarInt),
    CowVariant(VarInt),
    CowSoundVariant(VarInt),
    WolfVariant(VarInt),
    WolfSoundVariant(VarInt),
    FrogVariant(VarInt),
    PigVariant(VarInt),
    PigSoundVariant(VarInt),
    ChickenVariant(VarInt),
    ChickenSoundVariant(VarInt),
    ZombieNautilusVariant(VarInt),
    OptionalGlobalPos(Opt<GlobalPos>),
    PaintingVariant(HolderC<PaintingVariantDirect>),
    SnifferState(VarInt),
    ArmadilloState(VarInt),
    CopperGolemState(VarInt),
    WeatheringCopperState(VarInt),
    Vector3(Vec3f),
    Quaternion(Quaternion),
    ResolvableProfile(ResolvableProfile),
    HumanoidArm(HumanoidArm),
    /// 26.3+.
    DyeColor(VarInt),
);

/// `OPTIONAL_BLOCK_STATE`: 0 = empty, otherwise the state id itself.
pub struct OptBlockState;
impl C for OptBlockState {
    type T = Option<i32>;
    fn dec(r: &mut Rd, _v: Version) -> Res<Option<i32>> {
        let id = r.varint()?;
        Ok(if id == 0 { None } else { Some(id) })
    }
    fn enc(t: &Option<i32>, w: &mut Wr, _v: Version) {
        w.varint(t.unwrap_or(0))
    }
}

/// Registration order of `EntityDataSerializers` (identical in 26.1 and 26.2; 26.3 appends
/// `DyeColor`).
const ORDER: [Serializer; 44] = {
    use Serializer::*;
    [
        Byte, Int, Long, Float, String, Component, OptionalComponent, ItemStack, Boolean, Rotations,
        BlockPos, OptionalBlockPos, Direction, OptionalLivingEntityReference, BlockState, OptionalBlockState,
        Particle, Particles, VillagerData, OptionalUnsignedInt, Pose, CatVariant, CatSoundVariant, CowVariant,
        CowSoundVariant, WolfVariant, WolfSoundVariant, FrogVariant, PigVariant, PigSoundVariant, ChickenVariant,
        ChickenSoundVariant, ZombieNautilusVariant, OptionalGlobalPos, PaintingVariant, SnifferState,
        ArmadilloState, CopperGolemState, WeatheringCopperState, Vector3, Quaternion, ResolvableProfile,
        HumanoidArm, DyeColor,
    ]
};

impl Serializer {
    /// Serializers known to `v`, indexed by network id.
    pub fn table(v: Version) -> &'static [Serializer] {
        if v >= Version::V26_3 {
            &ORDER
        } else {
            &ORDER[..43]
        }
    }
    pub fn from_id(v: Version, id: i32) -> Option<Serializer> {
        Self::table(v).get(usize::try_from(id).ok()?).copied()
    }
    pub fn id(self, v: Version) -> Option<i32> {
        Self::table(v).iter().position(|s| *s == self).map(|i| i as i32)
    }
}

/// `SynchedEntityData.DataValue`.
#[derive(Clone, Debug, PartialEq)]
pub struct DataValue {
    /// Accessor index within the entity class hierarchy.
    pub id: u8,
    pub value: EntityData,
}

/// The packed item list of `ClientboundSetEntityDataPacket`: entries terminated by 0xFF.
pub struct DataValues;
impl C for DataValues {
    type T = Vec<DataValue>;
    fn dec(r: &mut Rd, v: Version) -> Res<Vec<DataValue>> {
        let mut out = Vec::new();
        loop {
            let id = r.u8()?;
            if id == 255 {
                return Ok(out);
            }
            let ty = r.varint()?;
            let s = Serializer::from_id(v, ty).ok_or_else(|| WireError::BadOwned(format!("unknown entity data serializer {ty}")))?;
            out.push(DataValue { id, value: EntityData::dec(s, r, v)? });
        }
    }
    fn enc(t: &Vec<DataValue>, w: &mut Wr, v: Version) {
        for d in t {
            w.u8(d.id);
            w.varint(d.value.serializer().id(v).unwrap_or(0));
            d.value.enc(w, v);
        }
        w.u8(255);
    }
}

pk!(
    /// `ClientboundSetEntityDataPacket`.
    SetEntityData { id: VarInt, items: DataValues }
);
