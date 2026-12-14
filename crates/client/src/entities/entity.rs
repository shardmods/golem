//! One client-side entity: the state of `Entity` / `LivingEntity` that decides where the entity
//! is, how big it is and how it relates to others. Methods keep the Java names.

use super::kinds::{Kind, TypeInfo};
use golem_math::{mth, BlockPos, Vec3, AABB};
use golem_proto::cb::entity_data::EntityData;
use golem_sim::player::Dimensions;

/// Handle of an entity slot in the [`super::store::Store`].
pub type H = u32;

/// `Pose` ordinals.
pub mod pose {
    pub const STANDING: i32 = 0;
    pub const FALL_FLYING: i32 = 1;
    pub const SLEEPING: i32 = 2;
    pub const SWIMMING: i32 = 3;
    pub const SPIN_ATTACK: i32 = 4;
    pub const CROUCHING: i32 = 5;
    pub const LONG_JUMPING: i32 = 6;
    pub const DYING: i32 = 7;
}

/// Entity data accessor ids (`SynchedEntityData.defineId` order per class).
pub mod data_id {
    pub const SHARED_FLAGS: u8 = 0;
    pub const NO_GRAVITY: u8 = 5;
    pub const POSE: u8 = 6;
    pub const LIVING_ENTITY_FLAGS: u8 = 8;
    pub const HEALTH: u8 = 9;
    pub const SLEEPING_POS: u8 = 14;
    /// `AgeableMob.DATA_BABY_ID` (after `Mob.DATA_MOB_FLAGS_ID` = 15)
    pub const AGEABLE_BABY: u8 = 16;
}

/// `InterpolationHandler`.
#[derive(Clone, Debug)]
pub struct Interpolation {
    /// `interpolationSteps`
    pub interpolation_steps: i32,
    /// `interpolationData.steps`
    pub steps: i32,
    pub position: Vec3,
    pub y_rot: f32,
    pub x_rot: f32,
    pub previous_tick_position: Option<Vec3>,
    /// `Vec2(xRot, yRot)`
    pub previous_tick_rot: Option<(f32, f32)>,
    /// 26.3 `SteppedInterpolationHandler` (living entities); `steps` mirrors its queue length.
    pub stepped: Option<Box<Stepped>>,
}

/// One queued step of a 26.3 `SteppedInterpolationHandler`.
#[derive(Clone, Copy, Debug)]
pub struct Step {
    pub position: Vec3,
    pub y_rot: f32,
    pub x_rot: f32,
    pub tick_offset: i32,
}

/// The state of 26.3's `SteppedInterpolationHandler.InterpolationData` besides the target.
#[derive(Clone, Debug)]
pub struct Stepped {
    pub remaining_steps: std::collections::VecDeque<Step>,
    /// `lastStepPosRot`
    pub last_step: (Vec3, f32, f32),
    pub current_step_ticks: f32,
    pub remaining_ticks: f32,
    pub interpolation_speed: f32,
}

impl Default for Stepped {
    fn default() -> Self {
        Stepped { remaining_steps: Default::default(), last_step: (Vec3::ZERO, 0.0, 0.0), current_step_ticks: 0.0, remaining_ticks: 0.0, interpolation_speed: 1.0 }
    }
}

impl Stepped {
    /// `addStep(position, yRot, xRot, interpolationSteps)`
    fn add_step(&mut self, position: Vec3, y_rot: f32, x_rot: f32, tick_offset: i32) {
        self.remaining_steps.push_back(Step { position, y_rot, x_rot, tick_offset });
        self.remaining_ticks += tick_offset as f32;
    }

    /// `getNewPositionAndRotation()`; `None` = the end target.
    pub fn new_position_and_rotation(&mut self) -> Option<(Vec3, f32, f32)> {
        while let Some(step) = self.remaining_steps.front().copied() {
            let offset = step.tick_offset;
            if self.current_step_ticks < offset as f32 {
                let a = self.current_step_ticks / offset as f32;
                let (lp, ly, lx) = self.last_step;
                let a64 = a as f64;
                let pos = Vec3::new(mth::lerp(a64, lp.x, step.position.x), mth::lerp(a64, lp.y, step.position.y), mth::lerp(a64, lp.z, step.position.z));
                return Some((pos, mth::rot_lerpf(a, ly, step.y_rot), mth::lerpf(a, lx, step.x_rot)));
            }
            self.current_step_ticks -= offset as f32;
            self.last_step = (step.position, step.y_rot, step.x_rot);
            self.remaining_steps.pop_front();
        }
        None
    }

    /// `advance(ticks, interpolationSteps)`
    pub fn advance(&mut self, mut ticks: f32, interpolation_steps: i32) {
        let target_speed = golem_math::java::maxf(self.remaining_ticks / interpolation_steps as f32, 1.0);
        self.interpolation_speed = mth::lerpf(1.0f32 / interpolation_steps as f32, self.interpolation_speed, target_speed);
        if ticks * self.interpolation_speed < self.remaining_ticks {
            ticks *= self.interpolation_speed;
        } else {
            ticks = self.remaining_ticks;
            self.interpolation_speed = 1.0;
        }
        self.current_step_ticks += ticks;
        self.remaining_ticks -= ticks;
    }

    /// `InterpolationData.addDelta` beyond the target: every queued step and the last step.
    pub fn add_delta(&mut self, d: Vec3) {
        for s in &mut self.remaining_steps {
            s.position = s.position.add_vec(d);
        }
        self.last_step.0 = self.last_step.0.add_vec(d);
    }

    /// `InterpolationData.addRotation` beyond the target.
    pub fn add_rotation(&mut self, y_rot: f32, x_rot: f32) {
        for s in &mut self.remaining_steps {
            s.y_rot += y_rot;
            s.x_rot += x_rot;
        }
        self.last_step.1 += y_rot;
        self.last_step.2 += x_rot;
    }
}

impl Interpolation {
    pub fn new(interpolation_steps: i32) -> Interpolation {
        Interpolation { interpolation_steps, steps: 0, position: Vec3::ZERO, y_rot: 0.0, x_rot: 0.0, previous_tick_position: None, previous_tick_rot: None, stepped: None }
    }

    /// A 26.3 `SteppedInterpolationHandler` with `entity.getType().updateInterval()` steps.
    pub fn new_stepped(interpolation_steps: i32) -> Interpolation {
        Interpolation { stepped: Some(Box::default()), ..Interpolation::new(interpolation_steps) }
    }

    /// `hasActiveInterpolation()`
    #[inline]
    pub fn has_active_interpolation(&self) -> bool {
        self.steps > 0
    }

    /// `cancel()`
    pub fn cancel(&mut self) {
        self.steps = 0;
        if let Some(s) = &mut self.stepped {
            // InterpolationData.reset(); the last position/rotation is kept (26.3)
            s.remaining_steps.clear();
            s.remaining_ticks = 0.0;
            s.interpolation_speed = 1.0;
            return;
        }
        self.previous_tick_position = None;
        self.previous_tick_rot = None;
    }
}

/// `Float.equals` / `Double.equals` semantics (`Objects.equals` on boxed values).
#[inline]
fn float_equals(a: f32, b: f32) -> bool {
    a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
}

/// `Leashable.LeashData` on the client: the holder as an entity id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LeashData {
    /// `delayedLeashHolderId` (0: none)
    pub delayed_id: i32,
    /// `leashHolder`, once `getLeashHolder()` found the delayed id in the level
    pub holder: Option<i32>,
}

pub struct Entity {
    pub id: i32,
    pub uuid: u128,
    /// Id into `minecraft:entity_type`.
    pub type_id: i32,
    pub info: &'static TypeInfo,
    pub kind: Kind,

    // ---- Entity ----
    pub position: Vec3,
    pub block_position: BlockPos,
    pub delta_movement: Vec3,
    pub y_rot: f32,
    pub x_rot: f32,
    pub xo: f64,
    pub yo: f64,
    pub zo: f64,
    pub y_rot_o: f32,
    pub x_rot_o: f32,
    pub bb: AABB,
    pub dimensions: Dimensions,
    pub on_ground: bool,
    pub no_physics: bool,
    pub first_tick: bool,
    pub tick_count: i32,
    /// `removalReason != null`
    pub removed: bool,
    pub vehicle: Option<H>,
    pub passengers: Vec<H>,
    pub boarding_cooldown: i32,
    /// `packetPositionCodec.base`
    pub codec_base: Vec3,
    pub interpolation: Option<Interpolation>,
    /// Synched entity data received so far, stored sparsely as `(accessor_id, value)`.
    /// Write it only through [`Entity::set_data`], which keeps the cached fields below in step.
    pub data: Vec<(u8, EntityData)>,
    /// `data_float(HEALTH, 1.0)` and `sleeping_pos()`, cached: they are read for every living
    /// entity every tick, and `data` is a separate allocation (a cache miss per entity).
    health_cache: f32,
    sleeping_cache: Option<BlockPos>,
    /// `getScoreboardName()`: profile name for players, the UUID string otherwise.
    pub scoreboard_name: String,

    // ---- LivingEntity ----
    pub y_head_rot: f32,
    pub y_head_rot_o: f32,
    pub y_body_rot: f32,
    /// `BodyRotationControl.headStableTime` / `lastStableYHeadRot`
    pub head_stable_time: i32,
    pub last_stable_y_head_rot: f32,
    pub lerp_y_head_rot: f64,
    pub lerp_head_steps: i32,
    pub death_time: i32,
    /// `attributes.getValue(Attributes.SCALE)` as last synced (`None`: attribute never sent).
    pub scale_attribute: Option<f64>,
    /// The scale attribute changed since the last `refreshDirtyAttributes()`.
    pub scale_dirty: bool,
    /// `Mob.isSaddled()`: the saddle slot holds a saddle (`ClientboundSetEquipmentPacket`).
    pub saddled: bool,
    /// `LivingEntity.equipment`, by `EquipmentSlot` ordinal (`ClientboundSetEquipmentPacket`);
    /// `None` until a slot is set.
    pub equipment: Option<Box<[golem_proto::item::ItemStack; 8]>>,
    /// `Leashable.getLeashData()` (mobs and boats; `ClientboundSetEntityLinkPacket`).
    pub leash: Option<LeashData>,
    /// `handleUpdateAttributes` snapshots received for this entity (attributes the movement
    /// simulation knows), in arrival order; replayed onto a simulation body.
    pub attribute_snapshots: Vec<(golem_sim::Attribute, f64, Vec<golem_sim::Modifier>)>,

    // ---- AbstractHorse ----
    pub horse: golem_sim::vehicle::HorseState,
    // ---- Pig / Strider ----
    /// `ItemBasedSteering`
    pub steering: golem_sim::vehicle::Steering,

    // ---- AbstractBoat ----
    /// Status, inputs and rotation speed (every boat tracks its status).
    pub boat: golem_sim::vehicle::BoatState,

    // ---- spawn ----
    /// `ClientboundAddEntityPacket.getData()` (each class reads it in `recreateFromPacket`).
    pub spawn_data: i32,
    /// `Projectile.owner` (`EntityReference`, by UUID): the entity whose id was the add packet's
    /// data, when the client knew it at spawn.
    pub owner: Option<u128>,
    /// Client-side state of the classes ported in `entities::remote` (per batch).
    pub class_state: super::remote::ClassStates,

    // ---- BlockAttachedEntity ----
    /// `pos`: the block the entity hangs on.
    pub attached_pos: BlockPos,

    // ---- FallingBlockEntity ----
    /// `blockState` (`Block.stateById(packet.getData())`).
    pub falling_block_state: u32,
    /// The simulation body while the client is authoritative for this vehicle (the local
    /// player controls it).
    pub body: Option<Box<golem_sim::LocalPlayer>>,

    // ---- RemotePlayer ----
    pub lerp_delta_movement: Vec3,
    pub lerp_delta_movement_steps: i32,

    // ---- store bookkeeping ----
    /// Sort key of the entity section this entity is filed under.
    pub(crate) section: (i32, u32, u32),
    /// The entity is in `ClientLevel.tickingEntities`.
    pub(crate) ticking: bool,
}

impl Entity {
    /// `new <Class>(type, level)`: position (0,0,0), default dimensions.
    pub fn new(id: i32, uuid: u128, type_id: i32, info: &'static TypeInfo) -> Entity {
        let dimensions = info.dimensions;
        let scoreboard_name = uuid_string(uuid);
        Entity {
            id,
            uuid,
            type_id,
            info,
            kind: info.kind,
            position: Vec3::ZERO,
            block_position: BlockPos::ZERO,
            delta_movement: Vec3::ZERO,
            y_rot: 0.0,
            x_rot: 0.0,
            xo: 0.0,
            yo: 0.0,
            zo: 0.0,
            y_rot_o: 0.0,
            x_rot_o: 0.0,
            bb: dimensions.make_bounding_box(0.0, 0.0, 0.0),
            dimensions,
            on_ground: false,
            no_physics: false,
            first_tick: true,
            tick_count: 0,
            removed: false,
            vehicle: None,
            passengers: Vec::new(),
            boarding_cooldown: 0,
            codec_base: Vec3::ZERO,
            interpolation: info.new_interpolation(),
            data: Vec::new(),
            health_cache: 1.0,
            sleeping_cache: None,
            scoreboard_name,
            y_head_rot: 0.0,
            y_head_rot_o: 0.0,
            y_body_rot: 0.0,
            head_stable_time: 0,
            last_stable_y_head_rot: 0.0,
            lerp_y_head_rot: 0.0,
            lerp_head_steps: 0,
            death_time: 0,
            scale_attribute: None,
            scale_dirty: false,
            saddled: false,
            equipment: None,
            leash: None,
            attribute_snapshots: Vec::new(),
            horse: Default::default(),
            steering: Default::default(),
            boat: Default::default(),
            spawn_data: 0,
            owner: None,
            class_state: Default::default(),
            attached_pos: BlockPos::ZERO,
            falling_block_state: 0,
            body: None,
            lerp_delta_movement: Vec3::ZERO,
            lerp_delta_movement_steps: 0,
            section: (0, 0, 0),
            ticking: false,
        }
    }

    // ---- entity data ----

    pub fn data(&self, id: u8) -> Option<&EntityData> {
        self.data.iter().find(|(k, _)| *k == id).map(|(_, v)| v)
    }
    /// Store a synched data value (and refresh the cached copies of hot values).
    pub fn set_data(&mut self, id: u8, value: EntityData) {
        if let Some((_, slot)) = self.data.iter_mut().find(|(k, _)| *k == id) {
            *slot = value;
        } else {
            if self.data.is_empty() {
                self.data.reserve_exact(1);
            }
            self.data.push((id, value));
        }
        if id == data_id::HEALTH {
            self.health_cache = self.data_float(data_id::HEALTH, 1.0);
        }
        if id == data_id::SLEEPING_POS {
            self.sleeping_cache = match self.data(data_id::SLEEPING_POS) {
                Some(EntityData::OptionalBlockPos(Some(p))) => Some(BlockPos::new(p.x, p.y, p.z)),
                _ => None,
            };
        }
    }
    pub fn data_byte(&self, id: u8) -> i8 {
        match self.data(id) {
            Some(EntityData::Byte(b)) => *b,
            _ => 0,
        }
    }
    pub fn data_bool(&self, id: u8) -> bool {
        matches!(self.data(id), Some(EntityData::Boolean(true)))
    }
    pub fn data_long(&self, id: u8, default: i64) -> i64 {
        match self.data(id) {
            Some(EntityData::Long(v)) => *v,
            _ => default,
        }
    }
    pub fn data_int(&self, id: u8, default: i32) -> i32 {
        match self.data(id) {
            Some(EntityData::Int(v)) => *v,
            _ => default,
        }
    }
    pub fn data_float(&self, id: u8, default: f32) -> f32 {
        match self.data(id) {
            Some(EntityData::Float(v)) => *v,
            _ => default,
        }
    }

    /// `getSharedFlag(flag)`
    #[inline]
    pub fn shared_flag(&self, flag: u8) -> bool {
        self.data_byte(data_id::SHARED_FLAGS) & (1 << flag) != 0
    }

    /// `getPose()` ordinal
    pub fn pose(&self) -> i32 {
        match self.data(data_id::POSE) {
            Some(EntityData::Pose(p)) => *p,
            _ => pose::STANDING,
        }
    }

    /// `LivingEntity.getHealth()` (`DATA_HEALTH_ID`, default 1.0; `Entity`: n/a)
    pub fn health(&self) -> f32 {
        debug_assert_eq!(self.health_cache.to_bits(), self.data_float(data_id::HEALTH, 1.0).to_bits(), "entity data written without set_data");
        self.health_cache
    }

    /// `LivingEntity.getSleepingPos()`
    pub fn sleeping_pos(&self) -> Option<BlockPos> {
        debug_assert!(
            self.sleeping_cache
                == match self.data(data_id::SLEEPING_POS) {
                    Some(EntityData::OptionalBlockPos(Some(p))) => Some(BlockPos::new(p.x, p.y, p.z)),
                    _ => None,
                },
            "entity data written without set_data"
        );
        self.sleeping_cache
    }

    /// `isAlive()`: `!isRemoved()`, and for living entities also `getHealth() > 0`.
    pub fn is_alive(&self) -> bool {
        !self.removed && (!self.info.living || self.health() > 0.0)
    }

    /// `LivingEntity.isBaby()` (`AgeableMob`; other baby flags are added per class).
    pub fn is_baby(&self) -> bool {
        self.info.ageable && self.data_bool(data_id::AGEABLE_BABY)
    }

    /// `LivingEntity.getAgeScale()`
    pub fn age_scale(&self) -> f32 {
        if self.is_baby() {
            0.5
        } else {
            1.0
        }
    }

    /// `LivingEntity.getScale()`
    pub fn scale(&self) -> f32 {
        self.scale_attribute.unwrap_or(1.0) as f32
    }

    /// `Entity.getDimensions(pose)`.
    pub fn get_dimensions(&self, pose: i32) -> Dimensions {
        // classes whose size comes from their synched data (entities::remote)
        if let Some(d) = super::remote::dimensions(self, pose) {
            return d;
        }
        if self.info.living {
            // LivingEntity.getDimensions: SLEEPING_DIMENSIONS or getDefaultDimensions(pose).scale(getScale())
            if pose == pose::SLEEPING {
                return Dimensions::fixed(0.2, 0.2, 0.2);
            }
            self.get_default_dimensions(pose).scale(self.scale())
        } else {
            self.info.dimensions
        }
    }

    /// `LivingEntity.getDefaultDimensions(pose)`
    fn get_default_dimensions(&self, pose: i32) -> Dimensions {
        match self.kind {
            // Avatar.POSES.getOrDefault(pose, STANDING_DIMENSIONS)
            Kind::RemotePlayer | Kind::LocalPlayer => match pose {
                pose::SLEEPING => Dimensions::fixed(0.2, 0.2, 0.2),
                pose::FALL_FLYING | pose::SWIMMING | pose::SPIN_ATTACK => Dimensions::scalable(0.6, 0.6, 0.4),
                pose::CROUCHING => Dimensions::scalable(0.6, 1.5, 1.27),
                pose::DYING => Dimensions::fixed(0.2, 0.2, 1.62),
                _ => Dimensions::scalable(0.6, 1.8, 1.62),
            },
            // getDefaultDimensions(pose): the type's dimensions per pose (sitting camels, ...)
            // scaled by getAgeScale(), or the class's own BABY_DIMENSIONS: as dumped from the game
            _ => match self.pose_facts(pose) {
                Some((p, _)) => p.dimensions,
                None => self.info.dimensions.scale(self.age_scale()),
            },
        }
    }

    /// The facts of `pose` for this entity's age, and whether they are the baby variant (whose
    /// dimensions and attachments already include the age scale).
    pub fn pose_facts(&self, pose: i32) -> Option<(&super::kinds::PoseFacts, bool)> {
        if self.is_baby() {
            if let Some(p) = self.info.baby_pose(pose) {
                return Some((p, true));
            }
            // no baby variant dumped: the adult facts, age-scaled by the caller
            return None;
        }
        self.info.pose(pose).map(|p| (p, false))
    }

    /// `makeBoundingBox(position)`
    pub fn make_bounding_box_at(&self, p: Vec3) -> AABB {
        // makeBoundingBox overrides (entities::remote)
        if let Some(bb) = super::remote::make_bounding_box(self, p) {
            return bb;
        }
        self.dimensions.make_bounding_box(p.x, p.y, p.z)
    }

    // ---- rotation ----

    /// `setYRot(yRot)`
    #[inline]
    pub fn set_y_rot(&mut self, y_rot: f32) {
        if y_rot.is_finite() {
            self.y_rot = y_rot;
        }
    }

    /// `setXRot(xRot)`: `Math.clamp(xRot % 360.0F, -90.0F, 90.0F)`
    #[inline]
    pub fn set_x_rot(&mut self, x_rot: f32) {
        if x_rot.is_finite() {
            self.x_rot = golem_math::java::minf(golem_math::java::maxf(x_rot % 360.0f32, -90.0), 90.0);
        }
    }

    /// `setRot(yRot, xRot)`
    pub fn set_rot(&mut self, y_rot: f32, x_rot: f32) {
        self.set_y_rot(y_rot % 360.0f32);
        self.set_x_rot(x_rot % 360.0f32);
    }

    /// `setOldPosAndRot()`
    pub fn set_old_pos_and_rot(&mut self) {
        self.xo = self.position.x;
        self.yo = self.position.y;
        self.zo = self.position.z;
        self.y_rot_o = self.y_rot;
        self.x_rot_o = self.x_rot;
    }

    /// `oldPosition()`
    pub fn old_position(&self) -> Vec3 {
        Vec3::new(self.xo, self.yo, self.zo)
    }

    /// `isInterpolating()`
    #[inline]
    pub fn is_interpolating(&self) -> bool {
        self.interpolation.as_ref().map(|i| i.has_active_interpolation()).unwrap_or(false)
    }

    /// `InterpolationHandler.position()`
    pub fn interpolation_position(&self) -> Vec3 {
        match &self.interpolation {
            Some(i) if i.steps > 0 => i.position,
            _ => self.position,
        }
    }
    /// `InterpolationHandler.yRot()`
    pub fn interpolation_y_rot(&self) -> f32 {
        match &self.interpolation {
            Some(i) if i.steps > 0 => i.y_rot,
            _ => self.y_rot,
        }
    }
    /// `InterpolationHandler.xRot()`
    pub fn interpolation_x_rot(&self) -> f32 {
        match &self.interpolation {
            Some(i) if i.steps > 0 => i.x_rot,
            _ => self.x_rot,
        }
    }

    /// The part of `InterpolationHandler.interpolateTo(position, yRot, xRot)` for
    /// `interpolationSteps != 0`. Returns false when `interpolationSteps == 0`, in which case the
    /// caller must `snapTo` and cancel.
    pub fn interpolate_to(&mut self, position: Vec3, y_rot: f32, x_rot: f32) -> bool {
        self.interpolate_to_path(position, None, y_rot, x_rot)
    }

    /// `interpolateTo(PositionPath, yRot, xRot)`; `path` is a 26.3 stepped path's
    /// `(position, tickOffset)` steps (`None`: linear, `position` only).
    pub fn interpolate_to_path(&mut self, position: Vec3, path: Option<&[(Vec3, i32)]>, y_rot: f32, x_rot: f32) -> bool {
        let (cur_pos, cur_y, cur_x) = (self.interpolation_position(), self.interpolation_y_rot(), self.interpolation_x_rot());
        let (pos_now, rot_now) = (self.position, (self.x_rot, self.y_rot));
        let (y_now, x_now) = (self.y_rot, self.x_rot);
        let Some(i) = &mut self.interpolation else { return false };
        if i.interpolation_steps == 0 {
            return false;
        }
        if let Some(st) = &mut i.stepped {
            // AbstractInterpolationHandler.interpolateTo: !hasActiveInterpolation() || !interpolationData().is(end, yRot, xRot)
            let active = !st.remaining_steps.is_empty();
            if !active || !(i.y_rot == y_rot && i.x_rot == x_rot && i.position.java_equals(&position)) {
                // SteppedInterpolationHandler.startInterpolating
                if !active {
                    st.last_step = (pos_now, y_now, x_now);
                    st.current_step_ticks = 1.0;
                }
                let n = i.interpolation_steps;
                if position.java_equals(&i.position) {
                    st.add_step(position, y_rot, x_rot, n);
                } else {
                    match path {
                        None => st.add_step(position, y_rot, x_rot, n),
                        Some(steps) if y_rot == i.y_rot && x_rot == i.x_rot => {
                            for &(p, t) in steps {
                                st.add_step(p, y_rot, x_rot, t);
                            }
                        }
                        Some(steps) => {
                            let total: i32 = steps.iter().map(|s| s.1).sum();
                            let mut offset = 0;
                            for &(p, t) in steps {
                                offset += t;
                                let a = offset as f32 / total as f32;
                                st.add_step(p, mth::rot_lerpf(a, i.y_rot, y_rot), mth::lerpf(a, i.x_rot, x_rot), t);
                            }
                        }
                    }
                }
                i.position = position;
                i.y_rot = y_rot;
                i.x_rot = x_rot;
                i.steps = st.remaining_steps.len() as i32;
                // setLastPositionAndRotation()
                i.previous_tick_position = Some(pos_now);
                i.previous_tick_rot = Some(rot_now);
                // entity.onInterpolationStart(this)
                super::remote::on_interpolation_start(self);
            }
            return true;
        }
        if !i.has_active_interpolation() || !float_equals(cur_y, y_rot) || !float_equals(cur_x, x_rot) || !cur_pos.java_equals(&position) {
            i.steps = i.interpolation_steps;
            i.position = position;
            i.y_rot = y_rot;
            i.x_rot = x_rot;
            i.previous_tick_position = Some(pos_now);
            i.previous_tick_rot = Some(rot_now);
            // onInterpolationStart.accept(this) (26.2) / entity.onInterpolationStart(this) (26.3)
            super::remote::on_interpolation_start(self);
        }
        true
    }

    /// `lerpHeadTo(yRot, steps)`
    pub fn lerp_head_to(&mut self, y_rot: f32, steps: i32) {
        if self.info.living {
            self.lerp_y_head_rot = y_rot as f64;
            self.lerp_head_steps = steps;
        }
        // Entity.lerpHeadTo -> setYHeadRot: a no-op for non-living entities
    }

    /// `LivingEntity.lerpHeadRotationStep(lerpHeadSteps, targetYHeadRot)`
    pub fn lerp_head_rotation_step(&mut self) {
        self.y_head_rot = mth::rot_lerp(1.0 / self.lerp_head_steps as f64, self.y_head_rot as f64, self.lerp_y_head_rot) as f32;
    }

    /// `lerpMotion(movement)`
    pub fn lerp_motion(&mut self, movement: Vec3) {
        // class overrides (entities::remote): AbstractArrow, minecart behaviours, ...
        if super::remote::lerp_motion(self, movement) {
            return;
        }
        if self.kind == Kind::RemotePlayer {
            self.lerp_delta_movement = movement;
            self.lerp_delta_movement_steps = self.info.update_interval + 1;
        } else {
            self.delta_movement = movement;
        }
    }

    /// `isVehicle()`
    #[inline]
    pub fn is_vehicle(&self) -> bool {
        !self.passengers.is_empty()
    }
    /// `isPassenger()`
    #[inline]
    pub fn is_passenger(&self) -> bool {
        self.vehicle.is_some()
    }

    /// `canBeCollidedWith(other)`
    pub fn can_be_collided_with(&self) -> bool {
        match self.kind {
            Kind::Boat => true,
            Kind::Shulker => self.is_alive(),
            _ => false,
        }
    }

    /// `isPickable()`
    pub fn is_pickable(&self) -> bool {
        match self.kind {
            Kind::LocalPlayer | Kind::RemotePlayer | Kind::Living | Kind::Bat | Kind::Parrot | Kind::Shulker | Kind::EnderDragon => !self.removed,
            Kind::ArmorStand => !self.removed,
            Kind::Boat | Kind::Minecart => !self.removed,
            _ => self.info.pickable_other && !self.removed,
        }
    }
}

/// `UUID.toString()`
pub fn uuid_string(u: u128) -> String {
    let b = u.to_be_bytes();
    let hex = |r: std::ops::Range<usize>| b[r].iter().map(|x| format!("{x:02x}")).collect::<String>();
    format!("{}-{}-{}-{}-{}", hex(0..4), hex(4..6), hex(6..8), hex(8..10), hex(10..16))
}

/// The fields `BodyRotationControl.clientTick()` reads and writes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BodyRot {
    pub y_rot: f32,
    pub y_body_rot: f32,
    pub y_head_rot: f32,
    pub head_stable_time: i32,
    pub last_stable_y_head_rot: f32,
}

impl BodyRot {
    /// `BodyRotationControl.clientTick()`; `xd`, `zd` = position - old position,
    /// `max_head` = `getMaxHeadYRot()`.
    pub fn client_tick(&mut self, xd: f64, zd: f64, first_passenger_is_mob: bool, max_head: f32) {
        // isMoving(): xd * xd + zd * zd > 2.5000003E-7F
        if xd * xd + zd * zd > 2.5000003E-7f32 as f64 {
            self.y_body_rot = self.y_rot;
            // rotateHeadIfNecessary()
            self.y_head_rot = mth::rotate_if_necessary(self.y_head_rot, self.y_body_rot, max_head);
            self.last_stable_y_head_rot = self.y_head_rot;
            self.head_stable_time = 0;
        } else if !first_passenger_is_mob {
            if (self.y_head_rot - self.last_stable_y_head_rot).abs() > 15.0 {
                self.head_stable_time = 0;
                self.last_stable_y_head_rot = self.y_head_rot;
                // rotateBodyIfNecessary()
                self.y_body_rot = mth::rotate_if_necessary(self.y_body_rot, self.y_head_rot, max_head);
            } else {
                self.head_stable_time += 1;
                if self.head_stable_time > 10 {
                    // rotateHeadTowardsFront()
                    let t = self.head_stable_time - 10;
                    let f = mth::clampf(t as f32 / 10.0f32, 0.0, 1.0);
                    let angle = max_head * (1.0f32 - f);
                    self.y_body_rot = mth::rotate_if_necessary(self.y_body_rot, self.y_head_rot, angle);
                }
            }
        }
    }
}

#[cfg(test)]
mod body_rot_golden {
    use super::BodyRot;

    /// Vectors from the real `BodyRotationControl` (crates/client/golden/java/egolden/GenBodyRot.java):
    /// `yRot yBodyRot yHeadRot headStableTime lastStable xd zd passengerMob maxHead -> yBodyRot yHeadRot headStableTime lastStable`
    #[test]
    fn matches_vanilla() {
        let data = include_str!("../../data/body_rot_26.2.txt");
        let mut n = 0;
        for line in data.lines().filter(|l| !l.is_empty()) {
            let f: Vec<&str> = line.split_whitespace().collect();
            let fl = |i: usize| f32::from_bits(u32::from_str_radix(f[i], 16).unwrap());
            let dl = |i: usize| f64::from_bits(u64::from_str_radix(f[i], 16).unwrap());
            let mut b = BodyRot { y_rot: fl(0), y_body_rot: fl(1), y_head_rot: fl(2), head_stable_time: f[3].parse().unwrap(), last_stable_y_head_rot: fl(4) };
            b.client_tick(dl(5), dl(6), f[7] == "1", f[8].parse::<i32>().unwrap() as f32);
            let want = BodyRot { y_rot: fl(0), y_body_rot: fl(10), y_head_rot: fl(11), head_stable_time: f[12].parse().unwrap(), last_stable_y_head_rot: fl(13) };
            assert_eq!((b.y_body_rot.to_bits(), b.y_head_rot.to_bits(), b.head_stable_time, b.last_stable_y_head_rot.to_bits()),
                (want.y_body_rot.to_bits(), want.y_head_rot.to_bits(), want.head_stable_time, want.last_stable_y_head_rot.to_bits()), "line {line}");
            n += 1;
        }
        assert!(n > 1000);
    }
}
