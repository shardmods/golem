//! Clientbound play-state packets (plus the "common" ones shared with configuration).

use crate::codec::*;
use crate::item::{Ingredient, ItemCost, OptStack, Particle, RecipeDisplay, SlotDisplay, Stack, StackTemplate};
use crate::types::*;
use crate::{en, pk};
use golem::nbt::Tag;
use golem::version::Version;
use golem::wire::{BlockPos, Rd, Res, WireError, Wr};

pk!(BundleDelimiter {});

pk!(
    /// `ClientboundAddEntityPacket`. Rotations are packed bytes (see `types::unpack_degrees`).
    AddEntity {
        id: VarInt,
        uuid: Uuid,
        /// Id into `minecraft:entity_type`.
        kind: VarInt,
        x: f64,
        y: f64,
        z: f64,
        movement: LpVec3,
        x_rot: i8,
        y_rot: i8,
        y_head_rot: i8,
        data: VarInt,
    }
);
pk!(
    /// `ClientboundAnimatePacket`. Action ids ≤ 26.2: 0 swing main hand, 2 wake up, 3 swing
    /// off hand, 4 critical hit, 5 magic critical hit. 26.3: 0 wake up, 1 critical hit,
    /// 2 magic critical hit (swings moved to `SwingAnimation`).
    Animate { id: VarInt, action: u8 }
);
pk!(
    /// `Stat`: id into `minecraft:stat_type`, then an id into that type's registry.
    Stat { kind: VarInt, value: VarInt }
);
pk!(AwardStats { stats: Map<Stat, VarInt> });
pk!(BlockChangedAck { sequence: VarInt });
pk!(BlockDestruction { id: VarInt, pos: BlockPos, progress: u8 });
pk!(
    /// `kind` is an id into `minecraft:block_entity_type`.
    BlockEntityData { pos: BlockPos, kind: VarInt, tag: Tag }
);
pk!(
    /// `block` is an id into `minecraft:block`.
    BlockEvent { pos: BlockPos, b0: u8, b1: u8, block: VarInt }
);
pk!(BlockUpdate { pos: BlockPos, block_state: VarInt });

/// `ClientboundBossEventPacket` operations. Colors: pink, blue, red, green, yellow, purple,
/// white. Overlays: progress, notched 6/10/12/20. Flags: 1 darken screen, 2 play music,
/// 4 create world fog.
#[derive(Clone, Debug, PartialEq)]
pub enum BossOp {
    Add { name: Component, progress: f32, color: i32, overlay: i32, flags: u8 },
    Remove,
    UpdateProgress(f32),
    UpdateName(Component),
    UpdateStyle { color: i32, overlay: i32 },
    UpdateProperties(u8),
}
#[derive(Clone, Debug, PartialEq)]
pub struct BossEvent {
    pub id: u128,
    pub op: BossOp,
}
impl C for BossEvent {
    type T = Self;
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        let id = r.uuid()?;
        let op = match r.varint()? {
            0 => BossOp::Add { name: Tag::dec(r, v)?, progress: r.f32()?, color: r.varint()?, overlay: r.varint()?, flags: r.u8()? },
            1 => BossOp::Remove,
            2 => BossOp::UpdateProgress(r.f32()?),
            3 => BossOp::UpdateName(Tag::dec(r, v)?),
            4 => BossOp::UpdateStyle { color: r.varint()?, overlay: r.varint()? },
            5 => BossOp::UpdateProperties(r.u8()?),
            _ => return bad("bad boss event operation"),
        };
        Ok(BossEvent { id, op })
    }
    fn enc(t: &Self, w: &mut Wr, v: Version) {
        w.uuid(t.id);
        match &t.op {
            BossOp::Add { name, progress, color, overlay, flags } => {
                w.varint(0);
                Tag::enc(name, w, v);
                w.f32(*progress);
                w.varint(*color);
                w.varint(*overlay);
                w.u8(*flags);
            }
            BossOp::Remove => w.varint(1),
            BossOp::UpdateProgress(p) => {
                w.varint(2);
                w.f32(*p)
            }
            BossOp::UpdateName(n) => {
                w.varint(3);
                Tag::enc(n, w, v)
            }
            BossOp::UpdateStyle { color, overlay } => {
                w.varint(4);
                w.varint(*color);
                w.varint(*overlay)
            }
            BossOp::UpdateProperties(f) => {
                w.varint(5);
                w.u8(*f)
            }
        }
    }
}

pk!(ChangeDifficulty { difficulty: Difficulty, locked: bool });
pk!(ChunkBatchFinished { batch_size: VarInt });
pk!(ChunkBatchStart {});
pk!(ClearTitles { reset_times: bool });
pk!(Suggestion { text: String, tooltip: Opt<Tag> });
pk!(CommandSuggestions { id: VarInt, start: VarInt, length: VarInt, suggestions: List<Suggestion> });
pk!(ContainerClose { container_id: VarInt });
pk!(ContainerSetContent { container_id: VarInt, state_id: VarInt, items: List<OptStack>, carried_item: OptStack });
pk!(ContainerSetData { container_id: VarInt, id: i16, value: i16 });
pk!(ContainerSetSlot { container_id: VarInt, state_id: VarInt, slot: i16, item_stack: OptStack });
pk!(CookieRequest { key: String });
pk!(Cooldown { cooldown_group: String, duration: VarInt });
en!(ChatCompletionAction { Add = 0, Remove = 1, Set = 2 });
pk!(CustomChatCompletions { action: ChatCompletionAction, entries: List<String> });
pk!(
    /// `source_type` is an id into the synced `damage_type` registry; entity ids are -1 when absent.
    DamageEvent {
        entity_id: VarInt,
        source_type: VarInt,
        source_cause_id: VarIntPlus1,
        source_direct_id: VarIntPlus1,
        source_position: Opt<Vec3>,
    }
);
pk!(
    /// `DebugSubscription.Update`/`Event`: `subscription` is an id into
    /// `minecraft:debug_subscription`; the value (for updates: a presence boolean first) is
    /// left undecoded — debug renderers are of no use to a headless client.
    DebugValue { subscription: VarInt, value_raw: Rest }
);
pk!(DebugBlockValue { block_pos: BlockPos, update: DebugValue });
pk!(DebugChunkValue { chunk_pos: ChunkPos, update: DebugValue });
pk!(DebugEntityValue { entity_id: VarInt, update: DebugValue });
pk!(DebugEvent { event: DebugValue });
pk!(
    /// `sample_type`: 0 = tick time.
    DebugSample { sample: LongArr, sample_type: VarInt }
);
pk!(DeleteChat { message_signature: PackedSignature });
pk!(Disconnect { reason: Tag });

pk!(
    /// `ChatTypeDecoration`. Parameters: 0 sender, 1 target, 2 content. `style` is NBT.
    ChatTypeDecoration { translation_key: String, parameters: List<VarInt>, style: Tag }
);
pk!(ChatTypeDirect { chat: ChatTypeDecoration, narration: ChatTypeDecoration });
pk!(
    /// `ChatType.Bound`: chat type (id into the synced `chat_type` registry, or inline).
    ChatTypeBound { chat_type: HolderC<ChatTypeDirect>, name: Tag, target_name: Opt<Tag> }
);
pk!(DisguisedChat { message: Tag, chat_type: ChatTypeBound });
pk!(EntityEvent { entity_id: I32, event_id: i8 });

pk!(PositionStep { position: Vec3, tick_offset: VarInt });
/// `ClientboundEntityPositionSyncPacket`. Up to 26.2 the packet carries a
/// `PositionMoveRotation`; 26.3 replaced it by a `PositionPath` and separate rotations.
#[derive(Clone, Debug, PartialEq)]
pub struct EntityPositionSync {
    pub id: i32,
    /// End position.
    pub position: Vec3,
    /// ≤ 26.2 only (zero in 26.3).
    pub delta_movement: Vec3,
    /// 26.3: intermediate steps of a stepped path (`None` = linear path).
    pub steps: Option<Vec<PositionStep>>,
    pub y_rot: f32,
    pub x_rot: f32,
    pub on_ground: bool,
}
impl C for EntityPositionSync {
    type T = Self;
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        let id = r.varint()?;
        if v >= Version::V26_3 {
            let (position, steps) = match r.varint()? {
                0 => (Vec3::dec(r, v)?, None),
                1 => {
                    let steps = <List<PositionStep>>::dec(r, v)?;
                    (steps.last().map(|s| s.position.clone()).unwrap_or(Vec3::ZERO), Some(steps))
                }
                _ => return bad("bad position path type"),
            };
            Ok(EntityPositionSync { id, position, delta_movement: Vec3::ZERO, steps, y_rot: r.f32()?, x_rot: r.f32()?, on_ground: r.bool()? })
        } else {
            let p = PositionMoveRotation::dec(r, v)?;
            Ok(EntityPositionSync {
                id,
                position: p.position,
                delta_movement: p.delta_movement,
                steps: None,
                y_rot: p.y_rot,
                x_rot: p.x_rot,
                on_ground: r.bool()?,
            })
        }
    }
    fn enc(t: &Self, w: &mut Wr, v: Version) {
        w.varint(t.id);
        if v >= Version::V26_3 {
            match &t.steps {
                None => {
                    w.varint(0);
                    Vec3::enc(&t.position, w, v)
                }
                Some(s) => {
                    w.varint(1);
                    <List<PositionStep>>::enc(s, w, v)
                }
            }
        } else {
            Vec3::enc(&t.position, w, v);
            Vec3::enc(&t.delta_movement, w, v);
        }
        w.f32(t.y_rot);
        w.f32(t.x_rot);
        w.bool(t.on_ground);
    }
}

pk!(ExplosionParticleInfo { particle: Particle, scaling: f32, speed: f32 });
pk!(WeightedExplosionParticle { value: ExplosionParticleInfo, weight: VarInt });
/// `ClientboundExplodePacket`.
#[derive(Clone, Debug, PartialEq)]
pub struct Explode {
    pub center: Vec3,
    pub radius: f32,
    pub block_count: i32,
    pub player_knockback: Option<Vec3>,
    pub explosion_particle: <Particle as C>::T,
    pub explosion_sound: SoundEvent,
    pub block_particles: Vec<WeightedExplosionParticle>,
    /// 26.3+ (true before).
    pub play_sound: bool,
}
impl C for Explode {
    type T = Self;
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        Ok(Explode {
            center: Vec3::dec(r, v)?,
            radius: r.f32()?,
            block_count: r.i32()?,
            player_knockback: <Opt<Vec3>>::dec(r, v)?,
            explosion_particle: Particle::dec(r, v)?,
            explosion_sound: SoundEventC::dec(r, v)?,
            block_particles: <List<WeightedExplosionParticle>>::dec(r, v)?,
            play_sound: if v >= Version::V26_3 { r.bool()? } else { true },
        })
    }
    fn enc(t: &Self, w: &mut Wr, v: Version) {
        Vec3::enc(&t.center, w, v);
        w.f32(t.radius);
        w.i32(t.block_count);
        <Opt<Vec3>>::enc(&t.player_knockback, w, v);
        Particle::enc(&t.explosion_particle, w, v);
        SoundEventC::enc(&t.explosion_sound, w, v);
        <List<WeightedExplosionParticle>>::enc(&t.block_particles, w, v);
        if v >= Version::V26_3 {
            w.bool(t.play_sound);
        }
    }
}

pk!(ForgetLevelChunk { pos: ChunkPos });
/// `ClientboundGameEventPacket` event ids.
pub mod game_event {
    pub const NO_RESPAWN_BLOCK_AVAILABLE: u8 = 0;
    pub const START_RAINING: u8 = 1;
    pub const STOP_RAINING: u8 = 2;
    pub const CHANGE_GAME_MODE: u8 = 3;
    pub const WIN_GAME: u8 = 4;
    pub const DEMO_EVENT: u8 = 5;
    pub const PLAY_ARROW_HIT_SOUND: u8 = 6;
    pub const RAIN_LEVEL_CHANGE: u8 = 7;
    pub const THUNDER_LEVEL_CHANGE: u8 = 8;
    pub const PUFFER_FISH_STING: u8 = 9;
    pub const GUARDIAN_ELDER_EFFECT: u8 = 10;
    pub const IMMEDIATE_RESPAWN: u8 = 11;
    pub const LIMITED_CRAFTING: u8 = 12;
    pub const LEVEL_CHUNKS_LOAD_START: u8 = 13;
}
pk!(GameEvent { event: u8, param: f32 });
pk!(GameRuleValues { values: Map<String, String> });
pk!(GameTestHighlightPos { absolute_pos: BlockPos, relative_pos: BlockPos });
pk!(MountScreenOpen { container_id: VarInt, inventory_columns: VarInt, entity_id: I32 });
pk!(HurtAnimation { id: VarInt, yaw: f32 });
pk!(InitializeBorder {
    new_center_x: f64,
    new_center_z: f64,
    old_size: f64,
    new_size: f64,
    lerp_time: VarLong,
    new_absolute_max_size: VarInt,
    warning_blocks: VarInt,
    warning_time: VarInt,
});
pk!(KeepAlive { id: i64 });
pk!(LevelEvent { kind: I32, pos: BlockPos, data: I32, global_event: bool });

/// `ClientboundLevelParticlesPacket`. 26.3 moved the particle first, split the max speed
/// per axis, made the count a varint and added a randomization type.
#[derive(Clone, Debug, PartialEq)]
pub struct LevelParticles {
    pub particle: <Particle as C>::T,
    pub override_limiter: bool,
    pub always_show: bool,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub x_dist: f32,
    pub y_dist: f32,
    pub z_dist: f32,
    /// ≤ 26.2: one speed, stored in all three.
    pub max_speed: [f32; 3],
    pub count: i32,
    /// 26.3+: 0 default, 1 alternative, 2 alternative with speed.
    pub randomization_type: i32,
}
impl C for LevelParticles {
    type T = Self;
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        if v >= Version::V26_3 {
            Ok(LevelParticles {
                particle: Particle::dec(r, v)?,
                override_limiter: r.bool()?,
                always_show: r.bool()?,
                x: r.f64()?,
                y: r.f64()?,
                z: r.f64()?,
                x_dist: r.f32()?,
                y_dist: r.f32()?,
                z_dist: r.f32()?,
                max_speed: [r.f32()?, r.f32()?, r.f32()?],
                count: r.varint()?,
                randomization_type: r.varint()?,
            })
        } else {
            let override_limiter = r.bool()?;
            let always_show = r.bool()?;
            let (x, y, z) = (r.f64()?, r.f64()?, r.f64()?);
            let (x_dist, y_dist, z_dist) = (r.f32()?, r.f32()?, r.f32()?);
            let s = r.f32()?;
            let count = r.i32()?;
            let particle = Particle::dec(r, v)?;
            Ok(LevelParticles { particle, override_limiter, always_show, x, y, z, x_dist, y_dist, z_dist, max_speed: [s; 3], count, randomization_type: 0 })
        }
    }
    fn enc(t: &Self, w: &mut Wr, v: Version) {
        let new = v >= Version::V26_3;
        if new {
            Particle::enc(&t.particle, w, v);
        }
        w.bool(t.override_limiter);
        w.bool(t.always_show);
        w.f64(t.x);
        w.f64(t.y);
        w.f64(t.z);
        w.f32(t.x_dist);
        w.f32(t.y_dist);
        w.f32(t.z_dist);
        if new {
            for s in t.max_speed {
                w.f32(s);
            }
            w.varint(t.count);
            w.varint(t.randomization_type);
        } else {
            w.f32(t.max_speed[0]);
            w.i32(t.count);
            Particle::enc(&t.particle, w, v);
        }
    }
}

/// `CommonPlayerSpawnInfo`.
#[derive(Clone, Debug, PartialEq)]
pub struct SpawnInfo {
    /// Id into the synced `dimension_type` registry.
    pub dimension_type: i32,
    pub dimension: Ident,
    /// Hashed seed.
    pub seed: i64,
    pub game_type: GameMode,
    pub previous_game_type: Option<GameMode>,
    pub is_debug: bool,
    pub is_flat: bool,
    pub last_death_location: Option<GlobalPos>,
    pub portal_cooldown: i32,
    pub sea_level: i32,
}
impl C for SpawnInfo {
    type T = Self;
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        let dimension_type = r.varint()?;
        let dimension = String::dec(r, v)?;
        let seed = r.i64()?;
        let (game_type, previous_game_type) = if v >= Version::V26_3 {
            let g = GameMode::dec(r, v)?;
            let p = match OptVarInt::dec(r, v)? {
                Some(id) => Some(GameMode::from_id(id).ok_or(WireError::Bad("bad previous game type"))?),
                None => None,
            };
            (g, p)
        } else {
            let g = GameModeByte::dec(r, v)?;
            // GameType.byNullableId: -1 => null.
            let p = r.i8()?;
            (g, if p == -1 { None } else { Some(GameMode::from_id(p as i32).unwrap_or(GameMode::Survival)) })
        };
        Ok(SpawnInfo {
            dimension_type,
            dimension,
            seed,
            game_type,
            previous_game_type,
            is_debug: r.bool()?,
            is_flat: r.bool()?,
            last_death_location: <Opt<GlobalPos>>::dec(r, v)?,
            portal_cooldown: r.varint()?,
            sea_level: r.varint()?,
        })
    }
    fn enc(t: &Self, w: &mut Wr, v: Version) {
        w.varint(t.dimension_type);
        w.str(&t.dimension);
        w.i64(t.seed);
        if v >= Version::V26_3 {
            GameMode::enc(&t.game_type, w, v);
            OptVarInt::enc(&t.previous_game_type.map(|g| g as i32), w, v);
        } else {
            w.i8(t.game_type as i8);
            w.i8(t.previous_game_type.map(|g| g as i8).unwrap_or(-1));
        }
        w.bool(t.is_debug);
        w.bool(t.is_flat);
        <Opt<GlobalPos>>::enc(&t.last_death_location, w, v);
        w.varint(t.portal_cooldown);
        w.varint(t.sea_level);
    }
}

/// `ClientboundLoginPacket`.
#[derive(Clone, Debug, PartialEq)]
pub struct Login {
    pub player_id: i32,
    pub hardcore: bool,
    pub levels: Vec<Ident>,
    pub max_players: i32,
    pub chunk_radius: i32,
    pub simulation_distance: i32,
    pub reduced_debug_info: bool,
    pub show_death_screen: bool,
    pub do_limited_crafting: bool,
    pub spawn_info: SpawnInfo,
    /// 26.2+ (false in 26.1).
    pub online_mode: bool,
    pub enforces_secure_chat: bool,
}
impl C for Login {
    type T = Self;
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        Ok(Login {
            player_id: r.i32()?,
            hardcore: r.bool()?,
            levels: <List<String>>::dec(r, v)?,
            max_players: r.varint()?,
            chunk_radius: r.varint()?,
            simulation_distance: r.varint()?,
            reduced_debug_info: r.bool()?,
            show_death_screen: r.bool()?,
            do_limited_crafting: r.bool()?,
            spawn_info: SpawnInfo::dec(r, v)?,
            online_mode: if v >= Version::V26_2 { r.bool()? } else { false },
            enforces_secure_chat: r.bool()?,
        })
    }
    fn enc(t: &Self, w: &mut Wr, v: Version) {
        w.i32(t.player_id);
        w.bool(t.hardcore);
        <List<String>>::enc(&t.levels, w, v);
        w.varint(t.max_players);
        w.varint(t.chunk_radius);
        w.varint(t.simulation_distance);
        w.bool(t.reduced_debug_info);
        w.bool(t.show_death_screen);
        w.bool(t.do_limited_crafting);
        SpawnInfo::enc(&t.spawn_info, w, v);
        if v >= Version::V26_2 {
            w.bool(t.online_mode);
        }
        w.bool(t.enforces_secure_chat);
    }
}

pk!(LowDiskSpaceWarning {});
pk!(
    /// `kind` is an id into `minecraft:map_decoration_type`.
    MapDecoration { kind: VarInt, x: i8, y: i8, rot: i8, name: Opt<Tag> }
);
/// `MapItemSavedData.MapPatch`.
#[derive(Clone, Debug, PartialEq)]
pub struct MapPatch {
    pub start_x: u8,
    pub start_y: u8,
    pub width: u8,
    pub height: u8,
    pub map_colors: Vec<u8>,
}
/// Optional map patch: a zero width byte means "none".
pub struct OptMapPatch;
impl C for OptMapPatch {
    type T = Option<MapPatch>;
    fn dec(r: &mut Rd, _v: Version) -> Res<Self::T> {
        let width = r.u8()?;
        if width == 0 {
            return Ok(None);
        }
        let height = r.u8()?;
        let start_x = r.u8()?;
        let start_y = r.u8()?;
        Ok(Some(MapPatch { start_x, start_y, width, height, map_colors: r.bytes()?.to_vec() }))
    }
    fn enc(t: &Self::T, w: &mut Wr, _v: Version) {
        match t {
            None => w.u8(0),
            Some(p) => {
                w.u8(p.width);
                w.u8(p.height);
                w.u8(p.start_x);
                w.u8(p.start_y);
                w.bytes(&p.map_colors);
            }
        }
    }
}
pk!(MapItemData { map_id: VarInt, scale: i8, locked: bool, decorations: Opt<List<MapDecoration>>, color_patch: OptMapPatch });
pk!(MerchantOffer {
    base_cost_a: ItemCost,
    result: Stack,
    cost_b: Opt<ItemCost>,
    out_of_stock: bool,
    uses: I32,
    max_uses: I32,
    xp: I32,
    special_price_diff: I32,
    price_multiplier: f32,
    demand: I32,
});
pk!(MerchantOffers {
    container_id: VarInt,
    offers: List<MerchantOffer>,
    villager_level: VarInt,
    villager_xp: VarInt,
    show_progress: bool,
    can_restock: bool,
});

/// One step of a 26.3 stepped `VecDelta`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeltaStep {
    pub ticks: i32,
    pub xa: i16,
    pub ya: i16,
    pub za: i16,
}
/// Position delta of `ClientboundMoveEntityPacket` in 1/4096 block units
/// (see `VecDeltaCodec`: new = (round(old * 4096) + delta) / 4096 per non-zero axis).
#[derive(Clone, Debug, PartialEq)]
pub enum VecDelta {
    Linear { xa: i16, ya: i16, za: i16 },
    /// 26.3+.
    Stepped(Vec<DeltaStep>),
}
impl VecDelta {
    fn dec_linear(r: &mut Rd) -> Res<Self> {
        Ok(VecDelta::Linear { xa: r.i16()?, ya: r.i16()?, za: r.i16()? })
    }
    fn dec_steps(r: &mut Rd, steps: i32) -> Res<Self> {
        if steps <= 0 {
            return Self::dec_linear(r);
        }
        if steps as usize > r.remaining() / 7 {
            return bad("VecDelta step count too large");
        }
        let mut v = Vec::with_capacity(steps as usize);
        for _ in 0..steps {
            let ticks = r.varint()?;
            v.push(DeltaStep { ticks, xa: r.i16()?, ya: r.i16()?, za: r.i16()? });
        }
        Ok(VecDelta::Stepped(v))
    }
    fn step_count(&self) -> i32 {
        match self {
            VecDelta::Linear { .. } => 0,
            VecDelta::Stepped(s) => s.len() as i32,
        }
    }
    fn enc(&self, w: &mut Wr) {
        match self {
            VecDelta::Linear { xa, ya, za } => {
                w.i16(*xa);
                w.i16(*ya);
                w.i16(*za);
            }
            VecDelta::Stepped(s) => {
                for st in s {
                    w.varint(st.ticks);
                    w.i16(st.xa);
                    w.i16(st.ya);
                    w.i16(st.za);
                }
            }
        }
    }
}
/// `ClientboundMoveEntityPacket.Pos`.
#[derive(Clone, Debug, PartialEq)]
pub struct MoveEntityPos {
    pub entity_id: i32,
    pub delta: VecDelta,
    pub on_ground: bool,
}
/// `ClientboundMoveEntityPacket.PosRot`.
#[derive(Clone, Debug, PartialEq)]
pub struct MoveEntityPosRot {
    pub entity_id: i32,
    pub delta: VecDelta,
    pub y_rot: i8,
    pub x_rot: i8,
    pub on_ground: bool,
}
/// `ClientboundMoveEntityPacket.Rot`.
#[derive(Clone, Debug, PartialEq)]
pub struct MoveEntityRot {
    pub entity_id: i32,
    pub y_rot: i8,
    pub x_rot: i8,
    pub on_ground: bool,
}
impl C for MoveEntityPos {
    type T = Self;
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        let entity_id = r.varint()?;
        if v >= Version::V26_3 {
            let props = r.varint()?;
            Ok(MoveEntityPos { entity_id, delta: VecDelta::dec_steps(r, ((props as u32) >> 1) as i32)?, on_ground: props & 1 != 0 })
        } else {
            Ok(MoveEntityPos { entity_id, delta: VecDelta::dec_linear(r)?, on_ground: r.bool()? })
        }
    }
    fn enc(t: &Self, w: &mut Wr, v: Version) {
        w.varint(t.entity_id);
        if v >= Version::V26_3 {
            w.varint(t.on_ground as i32 | t.delta.step_count() << 1);
            t.delta.enc(w);
        } else {
            t.delta.enc(w);
            w.bool(t.on_ground);
        }
    }
}
impl C for MoveEntityPosRot {
    type T = Self;
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        let entity_id = r.varint()?;
        if v >= Version::V26_3 {
            let props = r.varint()?;
            let delta = VecDelta::dec_steps(r, ((props as u32) >> 1) as i32)?;
            Ok(MoveEntityPosRot { entity_id, delta, y_rot: r.i8()?, x_rot: r.i8()?, on_ground: props & 1 != 0 })
        } else {
            Ok(MoveEntityPosRot { entity_id, delta: VecDelta::dec_linear(r)?, y_rot: r.i8()?, x_rot: r.i8()?, on_ground: r.bool()? })
        }
    }
    fn enc(t: &Self, w: &mut Wr, v: Version) {
        w.varint(t.entity_id);
        if v >= Version::V26_3 {
            w.varint(t.on_ground as i32 | t.delta.step_count() << 1);
            t.delta.enc(w);
            w.i8(t.y_rot);
            w.i8(t.x_rot);
        } else {
            t.delta.enc(w);
            w.i8(t.y_rot);
            w.i8(t.x_rot);
            w.bool(t.on_ground);
        }
    }
}
impl C for MoveEntityRot {
    type T = Self;
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        let entity_id = r.varint()?;
        if v >= Version::V26_3 {
            let on_ground = r.bool()?;
            Ok(MoveEntityRot { entity_id, y_rot: r.i8()?, x_rot: r.i8()?, on_ground })
        } else {
            Ok(MoveEntityRot { entity_id, y_rot: r.i8()?, x_rot: r.i8()?, on_ground: r.bool()? })
        }
    }
    fn enc(t: &Self, w: &mut Wr, v: Version) {
        w.varint(t.entity_id);
        if v >= Version::V26_3 {
            w.bool(t.on_ground);
            w.i8(t.y_rot);
            w.i8(t.x_rot);
        } else {
            w.i8(t.y_rot);
            w.i8(t.x_rot);
            w.bool(t.on_ground);
        }
    }
}

pk!(
    /// `NewMinecartBehavior.MinecartStep`; rotations are packed bytes.
    MinecartStep { position: Vec3, movement: Vec3, y_rot: i8, x_rot: i8, weight: f32 }
);
pk!(MoveMinecartAlongTrack { entity_id: VarInt, lerp_steps: List<MinecartStep> });
pk!(MoveVehicle { position: Vec3, y_rot: f32, x_rot: f32 });
pk!(OpenBook { hand: Hand });
pk!(
    /// `kind` is an id into `minecraft:menu`.
    OpenScreen { container_id: VarInt, kind: VarInt, title: Tag }
);
pk!(
    /// 26.3 sends a `SignTextSlot` id (1 = front) where older versions send a boolean; the
    /// bytes are identical.
    OpenSignEditor { pos: BlockPos, is_front_text: bool }
);
pk!(Ping { id: I32 });
pk!(PongResponse { time: i64 });
pk!(PlaceGhostRecipe { container_id: VarInt, recipe_display: RecipeDisplay });
pk!(
    /// `flags`: 1 invulnerable, 2 flying, 4 can fly, 8 instabuild.
    PlayerAbilities { flags: i8, flying_speed: f32, walking_speed: f32 }
);
pk!(PlayerChat {
    global_index: VarInt,
    sender: Uuid,
    index: VarInt,
    signature: Opt<MessageSignature>,
    body: PackedMessageBody,
    unsigned_content: Opt<Tag>,
    filter_mask: FilterMask,
    chat_type: ChatTypeBound,
});
pk!(PlayerCombatEnd { duration: VarInt });
pk!(PlayerCombatEnter {});
pk!(PlayerCombatKill { player_id: VarInt, message: Tag });
pk!(PlayerInfoRemove { profile_ids: List<Uuid> });

/// Action bits of `ClientboundPlayerInfoUpdatePacket` (enum-set order).
pub mod player_info_action {
    pub const ADD_PLAYER: u8 = 1 << 0;
    pub const INITIALIZE_CHAT: u8 = 1 << 1;
    pub const UPDATE_GAME_MODE: u8 = 1 << 2;
    pub const UPDATE_LISTED: u8 = 1 << 3;
    pub const UPDATE_LATENCY: u8 = 1 << 4;
    pub const UPDATE_DISPLAY_NAME: u8 = 1 << 5;
    pub const UPDATE_LIST_ORDER: u8 = 1 << 6;
    pub const UPDATE_HAT: u8 = 1 << 7;
}
/// One entry of a player info update; only the fields selected by the packet's `actions`
/// are present.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct PlayerInfoEntry {
    pub profile_id: u128,
    /// ADD_PLAYER: name and properties.
    pub profile: Option<(String, Vec<ProfileProperty>)>,
    /// INITIALIZE_CHAT: `Some(None)` clears the session.
    pub chat_session: Option<Option<ChatSessionData>>,
    /// UPDATE_GAME_MODE: game type id.
    pub game_mode: Option<i32>,
    pub listed: Option<bool>,
    pub latency: Option<i32>,
    /// UPDATE_DISPLAY_NAME: `Some(None)` clears it.
    pub display_name: Option<Option<Component>>,
    pub list_order: Option<i32>,
    pub show_hat: Option<bool>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerInfoUpdate {
    pub actions: u8,
    pub entries: Vec<PlayerInfoEntry>,
}
impl C for PlayerInfoUpdate {
    type T = Self;
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        use player_info_action::*;
        let actions = r.u8()?;
        let n = r.len()?;
        let mut entries = Vec::with_capacity(n.min(r.remaining()));
        for _ in 0..n {
            let mut e = PlayerInfoEntry { profile_id: r.uuid()?, ..Default::default() };
            if actions & ADD_PLAYER != 0 {
                e.profile = Some((String::dec(r, v)?, <List<ProfileProperty>>::dec(r, v)?));
            }
            if actions & INITIALIZE_CHAT != 0 {
                e.chat_session = Some(<Opt<ChatSessionData>>::dec(r, v)?);
            }
            if actions & UPDATE_GAME_MODE != 0 {
                e.game_mode = Some(r.varint()?);
            }
            if actions & UPDATE_LISTED != 0 {
                e.listed = Some(r.bool()?);
            }
            if actions & UPDATE_LATENCY != 0 {
                e.latency = Some(r.varint()?);
            }
            if actions & UPDATE_DISPLAY_NAME != 0 {
                e.display_name = Some(<Opt<Tag>>::dec(r, v)?);
            }
            if actions & UPDATE_LIST_ORDER != 0 {
                e.list_order = Some(r.varint()?);
            }
            if actions & UPDATE_HAT != 0 {
                e.show_hat = Some(r.bool()?);
            }
            entries.push(e);
        }
        Ok(PlayerInfoUpdate { actions, entries })
    }
    fn enc(t: &Self, w: &mut Wr, v: Version) {
        use player_info_action::*;
        w.u8(t.actions);
        w.varint(t.entries.len() as i32);
        for e in &t.entries {
            w.uuid(e.profile_id);
            if t.actions & ADD_PLAYER != 0 {
                let empty = (String::new(), Vec::new());
                let (name, props) = e.profile.as_ref().unwrap_or(&empty);
                w.str(name);
                <List<ProfileProperty>>::enc(props, w, v);
            }
            if t.actions & INITIALIZE_CHAT != 0 {
                <Opt<ChatSessionData>>::enc(&e.chat_session.clone().flatten(), w, v);
            }
            if t.actions & UPDATE_GAME_MODE != 0 {
                w.varint(e.game_mode.unwrap_or(0));
            }
            if t.actions & UPDATE_LISTED != 0 {
                w.bool(e.listed.unwrap_or(false));
            }
            if t.actions & UPDATE_LATENCY != 0 {
                w.varint(e.latency.unwrap_or(0));
            }
            if t.actions & UPDATE_DISPLAY_NAME != 0 {
                <Opt<Tag>>::enc(&e.display_name.clone().flatten(), w, v);
            }
            if t.actions & UPDATE_LIST_ORDER != 0 {
                w.varint(e.list_order.unwrap_or(0));
            }
            if t.actions & UPDATE_HAT != 0 {
                w.bool(e.show_hat.unwrap_or(false));
            }
        }
    }
}

en!(EntityAnchor { Feet = 0, Eyes = 1 });
/// `ClientboundPlayerLookAtPacket`.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerLookAt {
    pub from_anchor: EntityAnchor,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    /// Entity id and the anchor on it to look at.
    pub at_entity: Option<(i32, EntityAnchor)>,
}
impl C for PlayerLookAt {
    type T = Self;
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        let from_anchor = EntityAnchor::dec(r, v)?;
        let (x, y, z) = (r.f64()?, r.f64()?, r.f64()?);
        let at_entity = if r.bool()? { Some((r.varint()?, EntityAnchor::dec(r, v)?)) } else { None };
        Ok(PlayerLookAt { from_anchor, x, y, z, at_entity })
    }
    fn enc(t: &Self, w: &mut Wr, v: Version) {
        EntityAnchor::enc(&t.from_anchor, w, v);
        w.f64(t.x);
        w.f64(t.y);
        w.f64(t.z);
        match &t.at_entity {
            Some((id, a)) => {
                w.bool(true);
                w.varint(*id);
                EntityAnchor::enc(a, w, v)
            }
            None => w.bool(false),
        }
    }
}

pk!(
    /// `relatives`: `types::relative` bits. The client must answer with `AcceptTeleportation`.
    PlayerPosition { id: VarInt, change: PositionMoveRotation, relatives: I32 }
);
pk!(PlayerRotation { y_rot: f32, relative_y: bool, x_rot: f32, relative_x: bool });
pk!(RecipeDisplayEntry {
    id: VarInt,
    display: RecipeDisplay,
    group: OptVarInt,
    /// Id into `minecraft:recipe_book_category`.
    category: VarInt,
    crafting_requirements: Opt<List<Ingredient>>,
});
pk!(
    /// `flags`: 1 notification, 2 highlight.
    RecipeBookAddEntry { contents: RecipeDisplayEntry, flags: i8 }
);
pk!(RecipeBookAdd { entries: List<RecipeBookAddEntry>, replace: bool });
pk!(RecipeBookRemove { recipes: List<VarInt> });
pk!(RecipeBookTypeSettings { open: bool, filtering: bool });
pk!(RecipeBookSettings {
    crafting: RecipeBookTypeSettings,
    furnace: RecipeBookTypeSettings,
    blast_furnace: RecipeBookTypeSettings,
    smoker: RecipeBookTypeSettings,
});
pk!(RemoveEntities { entity_ids: VarIntArr });
pk!(
    /// `effect` is an id into `minecraft:mob_effect`.
    RemoveMobEffect { entity_id: VarInt, effect: VarInt }
);
pk!(ResetScore { owner: String, objective_name: Opt<String> });
pk!(ResourcePackPop { id: Opt<Uuid> });
pk!(ResourcePackPush { id: Uuid, url: String, hash: String, required: bool, prompt: Opt<Tag> });
pk!(
    /// `data_to_keep`: 1 attribute modifiers, 2 entity data.
    Respawn { spawn_info: SpawnInfo, data_to_keep: i8 }
);
pk!(RotateHead { entity_id: VarInt, y_head_rot: i8 });

/// `ClientboundSectionBlocksUpdatePacket`.
#[derive(Clone, Debug, PartialEq)]
pub struct SectionBlocksUpdate {
    pub section_pos: SectionPos,
    /// Each change: `state_id << 12 | (x << 8 | z << 4 | y)` (section-local coordinates).
    pub changes: Vec<i64>,
}
impl SectionBlocksUpdate {
    /// `(local x, local y, local z, block state id)` of every change.
    pub fn iter(&self) -> impl Iterator<Item = (u8, u8, u8, i32)> + '_ {
        self.changes.iter().map(|c| {
            let p = (*c & 4095) as u16;
            ((p >> 8 & 15) as u8, (p & 15) as u8, (p >> 4 & 15) as u8, ((*c as u64) >> 12) as i32)
        })
    }
}
impl C for SectionBlocksUpdate {
    type T = Self;
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        Ok(SectionBlocksUpdate { section_pos: SectionPos::dec(r, v)?, changes: r.vec(|r| r.varlong())? })
    }
    fn enc(t: &Self, w: &mut Wr, v: Version) {
        SectionPos::enc(&t.section_pos, w, v);
        w.vec(&t.changes, |w, c| w.varlong(*c));
    }
}

pk!(SelectAdvancementsTab { tab: Opt<String> });
pk!(ServerData { motd: Tag, icon_bytes: Opt<Bytes> });
pk!(SetActionBarText { text: Tag });
pk!(SetBorderCenter { new_center_x: f64, new_center_z: f64 });
pk!(SetBorderLerpSize { old_size: f64, new_size: f64, lerp_time: VarLong });
pk!(SetBorderSize { size: f64 });
pk!(SetBorderWarningDelay { warning_delay: VarInt });
pk!(SetBorderWarningDistance { warning_blocks: VarInt });
pk!(SetCamera { camera_id: VarInt });
pk!(SetChunkCacheCenter { x: VarInt, z: VarInt });
pk!(SetChunkCacheRadius { radius: VarInt });
pk!(SetCursorItem { contents: OptStack });
pk!(
    /// `LevelData.RespawnData`.
    SetDefaultSpawnPosition { global_pos: GlobalPos, yaw: f32, pitch: f32 }
);
pk!(
    /// `slot`: 0 list, 1 sidebar, 2 below name, 3.. team sidebars.
    SetDisplayObjective { slot: VarInt, objective_name: String }
);
pk!(SetEntityLink { source_id: I32, dest_id: I32 });
pk!(SetEntityMotion { id: VarInt, movement: LpVec3 });

/// `ClientboundSetEquipmentPacket`: slots are chained with a continuation bit.
#[derive(Clone, Debug, PartialEq)]
pub struct SetEquipment {
    pub entity: i32,
    pub slots: Vec<(EquipmentSlot, <OptStack as C>::T)>,
}
impl C for SetEquipment {
    type T = Self;
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        let entity = r.varint()?;
        let mut slots = Vec::new();
        loop {
            let b = r.i8()?;
            let slot = EquipmentSlot::from_id((b & 127) as i32).ok_or(WireError::Bad("bad equipment slot"))?;
            slots.push((slot, OptStack::dec(r, v)?));
            if b as u8 & 0x80 == 0 {
                return Ok(SetEquipment { entity, slots });
            }
        }
    }
    fn enc(t: &Self, w: &mut Wr, v: Version) {
        w.varint(t.entity);
        for (i, (slot, stack)) in t.slots.iter().enumerate() {
            let cont = i + 1 != t.slots.len();
            w.u8(*slot as u8 | if cont { 0x80 } else { 0 });
            OptStack::enc(stack, w, v);
        }
    }
}

pk!(SetExperience { experience_progress: f32, experience_level: VarInt, total_experience: VarInt });
pk!(SetHealth { health: f32, food: VarInt, saturation: f32 });
pk!(SetHeldSlot { slot: VarInt });

/// `NumberFormat` (`minecraft:number_format_type`: blank, styled, fixed).
#[derive(Clone, Debug, PartialEq)]
pub enum NumberFormat {
    Blank,
    /// A `Style` as NBT.
    Styled(Tag),
    Fixed(Component),
}
impl C for NumberFormat {
    type T = Self;
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        Ok(match r.varint()? {
            0 => NumberFormat::Blank,
            1 => NumberFormat::Styled(Tag::dec(r, v)?),
            2 => NumberFormat::Fixed(Tag::dec(r, v)?),
            _ => return bad("bad number format type"),
        })
    }
    fn enc(t: &Self, w: &mut Wr, v: Version) {
        match t {
            NumberFormat::Blank => w.varint(0),
            NumberFormat::Styled(s) => {
                w.varint(1);
                Tag::enc(s, w, v)
            }
            NumberFormat::Fixed(c) => {
                w.varint(2);
                Tag::enc(c, w, v)
            }
        }
    }
}

/// `ClientboundSetObjectivePacket`: `method` 0 add, 1 remove, 2 change.
#[derive(Clone, Debug, PartialEq)]
pub struct SetObjective {
    pub objective_name: String,
    pub method: i8,
    /// Present for add/change: display name, render type (0 integer, 1 hearts), number format.
    pub params: Option<(Component, i32, Option<NumberFormat>)>,
}
impl C for SetObjective {
    type T = Self;
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        let objective_name = String::dec(r, v)?;
        let method = r.i8()?;
        let params = if method == 0 || method == 2 { Some((Tag::dec(r, v)?, r.varint()?, <Opt<NumberFormat>>::dec(r, v)?)) } else { None };
        Ok(SetObjective { objective_name, method, params })
    }
    fn enc(t: &Self, w: &mut Wr, v: Version) {
        w.str(&t.objective_name);
        w.i8(t.method);
        if let Some((name, render, fmt)) = &t.params {
            Tag::enc(name, w, v);
            w.varint(*render);
            <Opt<NumberFormat>>::enc(fmt, w, v);
        }
    }
}

pk!(SetPassengers { vehicle: VarInt, passengers: VarIntArr });
pk!(SetPlayerInventory { slot: VarInt, contents: OptStack });

/// Team parameters of `ClientboundSetPlayerTeamPacket`.
#[derive(Clone, Debug, PartialEq)]
pub struct TeamParameters {
    pub display_name: Component,
    pub player_prefix: Component,
    pub player_suffix: Component,
    /// 0 always, 1 never, 2 hide for other teams, 3 hide for own team.
    pub name_tag_visibility: i32,
    /// 0 always, 1 never, 2 push other teams, 3 push own team.
    pub collision_rule: i32,
    /// `ChatFormatting` ordinal: 0..=15 colors (same ids as `TeamColor`), 16..=20 styles,
    /// 21 reset. `None` (26.2+) and reset (26.1) both mean "no color".
    pub color: Option<i32>,
    /// 1 allow friendly fire, 2 see friendly invisibles.
    pub options: i8,
}
impl TeamParameters {
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        if v >= Version::V26_2 {
            Ok(TeamParameters {
                display_name: Tag::dec(r, v)?,
                player_prefix: Tag::dec(r, v)?,
                player_suffix: Tag::dec(r, v)?,
                name_tag_visibility: r.varint()?,
                collision_rule: r.varint()?,
                color: <Opt<VarInt>>::dec(r, v)?,
                options: r.i8()?,
            })
        } else {
            let display_name = Tag::dec(r, v)?;
            let options = r.i8()?;
            let name_tag_visibility = r.varint()?;
            let collision_rule = r.varint()?;
            let color = Some(r.varint()?);
            Ok(TeamParameters { display_name, player_prefix: Tag::dec(r, v)?, player_suffix: Tag::dec(r, v)?, name_tag_visibility, collision_rule, color, options })
        }
    }
    fn enc(&self, w: &mut Wr, v: Version) {
        if v >= Version::V26_2 {
            Tag::enc(&self.display_name, w, v);
            Tag::enc(&self.player_prefix, w, v);
            Tag::enc(&self.player_suffix, w, v);
            w.varint(self.name_tag_visibility);
            w.varint(self.collision_rule);
            <Opt<VarInt>>::enc(&self.color, w, v);
            w.i8(self.options);
        } else {
            Tag::enc(&self.display_name, w, v);
            w.i8(self.options);
            w.varint(self.name_tag_visibility);
            w.varint(self.collision_rule);
            w.varint(self.color.unwrap_or(21));
            Tag::enc(&self.player_prefix, w, v);
            Tag::enc(&self.player_suffix, w, v);
        }
    }
}
/// `ClientboundSetPlayerTeamPacket`: `method` 0 add, 1 remove, 2 change, 3 join, 4 leave.
#[derive(Clone, Debug, PartialEq)]
pub struct SetPlayerTeam {
    pub name: String,
    pub method: i8,
    /// Present for add/change.
    pub parameters: Option<TeamParameters>,
    /// Present (possibly empty) for add/join/leave.
    pub players: Vec<String>,
}
impl C for SetPlayerTeam {
    type T = Self;
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        let name = String::dec(r, v)?;
        let method = r.i8()?;
        let parameters = if method == 0 || method == 2 { Some(TeamParameters::dec(r, v)?) } else { None };
        let players = if method == 0 || method == 3 || method == 4 { <List<String>>::dec(r, v)? } else { Vec::new() };
        Ok(SetPlayerTeam { name, method, parameters, players })
    }
    fn enc(t: &Self, w: &mut Wr, v: Version) {
        w.str(&t.name);
        w.i8(t.method);
        if t.method == 0 || t.method == 2 {
            if let Some(p) = &t.parameters {
                p.enc(w, v);
            }
        }
        if t.method == 0 || t.method == 3 || t.method == 4 {
            <List<String>>::enc(&t.players, w, v);
        }
    }
}

pk!(SetScore { owner: String, objective_name: String, score: VarInt, display: Opt<Tag>, number_format: Opt<NumberFormat> });
pk!(SetSimulationDistance { simulation_distance: VarInt });
pk!(SetSubtitleText { text: Tag });
pk!(ClockNetworkState { total_ticks: VarLong, partial_tick: f32, rate: f32 });
pk!(
    /// Clock keys are ids into the synced `world_clock` registry.
    SetTime { game_time: i64, clock_updates: Map<VarInt, ClockNetworkState> }
);
pk!(SetTitleText { text: Tag });
pk!(SetTitlesAnimation { fade_in: I32, stay: I32, fade_out: I32 });
pk!(SoundEntity { sound: SoundEventC, source: SoundSource, id: VarInt, volume: f32, pitch: f32, seed: i64 });
pk!(
    /// Position is fixed-point: block coordinate × 8.
    Sound { sound: SoundEventC, source: SoundSource, x: I32, y: I32, z: I32, volume: f32, pitch: f32, seed: i64 }
);
pk!(StartConfiguration {});

/// `ClientboundStopSoundPacket`.
#[derive(Clone, Debug, PartialEq)]
pub struct StopSound {
    pub source: Option<SoundSource>,
    pub name: Option<Ident>,
}
impl C for StopSound {
    type T = Self;
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        let flags = r.i8()?;
        let source = if flags & 1 != 0 { Some(SoundSource::dec(r, v)?) } else { None };
        let name = if flags & 2 != 0 { Some(String::dec(r, v)?) } else { None };
        Ok(StopSound { source, name })
    }
    fn enc(t: &Self, w: &mut Wr, v: Version) {
        w.u8(t.source.is_some() as u8 | (t.name.is_some() as u8) << 1);
        if let Some(s) = &t.source {
            SoundSource::enc(s, w, v);
        }
        if let Some(n) = &t.name {
            w.str(n);
        }
    }
}

pk!(StoreCookie { key: String, payload: Bytes });
pk!(SystemChat { content: Tag, overlay: bool });
pk!(TabList { header: Tag, footer: Tag });
pk!(TagQuery { transaction_id: VarInt, tag: OptNbt });
pk!(TakeItemEntity { item_id: VarInt, player_id: VarInt, amount: VarInt });
pk!(TeleportEntity { id: VarInt, change: PositionMoveRotation, relatives: I32, on_ground: bool });
pk!(TestInstanceBlockStatus { status: Tag, size: Opt<Vec3i> });
pk!(TickingState { tick_rate: f32, is_frozen: bool });
pk!(TickingStep { tick_steps: VarInt });
pk!(Transfer { host: String, port: VarInt });

/// `DisplayInfo` (26.3 moved the tree position out into [`AdvancementEntry`]).
#[derive(Clone, Debug, PartialEq)]
pub struct AdvancementDisplay {
    pub title: Component,
    pub description: Component,
    pub icon: <StackTemplate as C>::T,
    /// 0 task, 1 challenge, 2 goal.
    pub kind: i32,
    pub background: Option<Ident>,
    pub show_toast: bool,
    pub hidden: bool,
}
/// `AdvancementHolder` plus its position in the advancement tree.
#[derive(Clone, Debug, PartialEq)]
pub struct AdvancementEntry {
    pub id: Ident,
    pub parent: Option<Ident>,
    pub display: Option<AdvancementDisplay>,
    pub requirements: Vec<Vec<String>>,
    pub sends_telemetry_event: bool,
    /// Tree position. ≤ 26.2: only sent with a display (0 otherwise). 26.3: always sent.
    pub x: f32,
    pub y: f32,
}
impl C for AdvancementEntry {
    type T = Self;
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        let new = v >= Version::V26_3;
        let id = String::dec(r, v)?;
        let parent = <Opt<String>>::dec(r, v)?;
        let (mut x, mut y) = (0.0, 0.0);
        let display = if r.bool()? {
            let title = Tag::dec(r, v)?;
            let description = Tag::dec(r, v)?;
            let icon = StackTemplate::dec(r, v)?;
            let kind = r.varint()?;
            let flags = r.i32()?;
            let background = if flags & 1 != 0 { Some(String::dec(r, v)?) } else { None };
            if !new {
                x = r.f32()?;
                y = r.f32()?;
            }
            Some(AdvancementDisplay { title, description, icon, kind, background, show_toast: flags & 2 != 0, hidden: flags & 4 != 0 })
        } else {
            None
        };
        let requirements = <List<List<String>>>::dec(r, v)?;
        let sends_telemetry_event = r.bool()?;
        if new {
            x = r.f32()?;
            y = r.f32()?;
        }
        Ok(AdvancementEntry { id, parent, display, requirements, sends_telemetry_event, x, y })
    }
    fn enc(t: &Self, w: &mut Wr, v: Version) {
        let new = v >= Version::V26_3;
        w.str(&t.id);
        <Opt<String>>::enc(&t.parent, w, v);
        match &t.display {
            Some(d) => {
                w.bool(true);
                Tag::enc(&d.title, w, v);
                Tag::enc(&d.description, w, v);
                StackTemplate::enc(&d.icon, w, v);
                w.varint(d.kind);
                w.i32(d.background.is_some() as i32 | (d.show_toast as i32) << 1 | (d.hidden as i32) << 2);
                if let Some(b) = &d.background {
                    w.str(b);
                }
                if !new {
                    w.f32(t.x);
                    w.f32(t.y);
                }
            }
            None => w.bool(false),
        }
        <List<List<String>>>::enc(&t.requirements, w, v);
        w.bool(t.sends_telemetry_event);
        if new {
            w.f32(t.x);
            w.f32(t.y);
        }
    }
}
pk!(
    /// `AdvancementProgress`: criterion name → obtained time (epoch millis) if done.
    AdvancementProgress { criteria: Map<String, Opt<i64>> }
);
pk!(UpdateAdvancements {
    reset: bool,
    added: List<AdvancementEntry>,
    removed: List<String>,
    progress: Map<String, AdvancementProgress>,
    show_advancements: bool,
});

pk!(
    /// `operation`: 0 add value, 1 add multiplied base, 2 add multiplied total.
    AttributeModifier { id: String, amount: f64, operation: VarInt }
);
pk!(
    /// `attribute` is an id into `minecraft:attribute`.
    AttributeSnapshot { attribute: VarInt, base: f64, modifiers: List<AttributeModifier> }
);
pk!(UpdateAttributes { entity_id: VarInt, attributes: List<AttributeSnapshot> });
pk!(
    /// `flags`: 1 ambient, 2 visible, 4 show icon, 8 blend.
    UpdateMobEffect { entity_id: VarInt, effect: VarInt, amplifier: VarInt, duration_ticks: VarInt, flags: i8 }
);
pk!(StonecutterRecipe { input: Ingredient, option_display: SlotDisplay });
pk!(
    /// `item_sets`: recipe property set name → item ids.
    UpdateRecipes { item_sets: Map<String, List<VarInt>>, stonecutter_recipes: List<StonecutterRecipe> }
);
pk!(
    /// Registry name → (tag name → entry ids).
    UpdateTags { tags: Map<String, Map<String, VarIntArr>> }
);
pk!(ProjectilePower { id: VarInt, acceleration_power: f64 });
pk!(CustomReportDetails { details: Map<String, String> });
pk!(
    /// `kind`: a known link type id (0 bug report, 1 community guidelines, 2 support,
    /// 3 status, 4 feedback, 5 community, 6 website, 7 forums, 8 news, 9 announcements) or a
    /// custom label.
    ServerLink { kind: EitherC<VarInt, Tag>, link: String }
);
pk!(ServerLinks { links: List<ServerLink> });

/// `TrackedWaypoint` contents.
#[derive(Clone, Debug, PartialEq)]
pub enum WaypointKind {
    Empty,
    Vec3i { x: i32, y: i32, z: i32 },
    Chunk { x: i32, z: i32 },
    Azimuth(f32),
}
/// `ClientboundTrackedWaypointPacket`.
#[derive(Clone, Debug, PartialEq)]
pub struct Waypoint {
    /// 0 track, 1 untrack, 2 update.
    pub operation: i32,
    /// Entity UUID or a free-form name.
    pub identifier: Either<u128, String>,
    pub icon_style: Ident,
    /// RGB.
    pub icon_color: Option<[u8; 3]>,
    pub kind: WaypointKind,
}
impl C for Waypoint {
    type T = Self;
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        let operation = r.varint()?;
        let identifier = <EitherC<Uuid, String>>::dec(r, v)?;
        let icon_style = String::dec(r, v)?;
        let icon_color = <Opt<Fixed<3>>>::dec(r, v)?;
        let kind = match r.varint()? {
            0 => WaypointKind::Empty,
            1 => WaypointKind::Vec3i { x: r.varint()?, y: r.varint()?, z: r.varint()? },
            2 => WaypointKind::Chunk { x: r.varint()?, z: r.varint()? },
            3 => WaypointKind::Azimuth(r.f32()?),
            _ => return bad("bad waypoint type"),
        };
        Ok(Waypoint { operation, identifier, icon_style, icon_color, kind })
    }
    fn enc(t: &Self, w: &mut Wr, v: Version) {
        w.varint(t.operation);
        <EitherC<Uuid, String>>::enc(&t.identifier, w, v);
        w.str(&t.icon_style);
        <Opt<Fixed<3>>>::enc(&t.icon_color, w, v);
        match &t.kind {
            WaypointKind::Empty => w.varint(0),
            WaypointKind::Vec3i { x, y, z } => {
                w.varint(1);
                w.varint(*x);
                w.varint(*y);
                w.varint(*z)
            }
            WaypointKind::Chunk { x, z } => {
                w.varint(2);
                w.varint(*x);
                w.varint(*z)
            }
            WaypointKind::Azimuth(a) => {
                w.varint(3);
                w.f32(*a)
            }
        }
    }
}

pk!(ClearDialog {});
pk!(
    /// Play state: a dialog from the synced `dialog` registry, or an inline definition (NBT).
    ShowDialog { dialog: HolderC<Tag> }
);
pk!(
    /// 26.3+.
    AddTransientBlock { pos: BlockPos, block_state: VarInt }
);
pk!(
    /// 26.3+.
    PostEffects { post_effects: List<String> }
);
pk!(
    /// 26.3+. `animation_type`: 0 none, 1 whack, 2 stab.
    SwingAnimation { entity_id: VarInt, hand: Hand, animation_type: VarInt, duration: VarInt }
);
