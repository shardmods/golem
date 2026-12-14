//! The local player as the vanilla client simulates it.
//!
//! One struct, [`LocalPlayer`], holds the state of the whole Java class chain
//! `Entity → LivingEntity → Avatar → Player → AbstractClientPlayer → LocalPlayer`.
//! The methods are split over files by the Java class they port and keep the Java
//! names (snake_case); each carries a comment naming the Java method.

mod entity;
mod living;
mod local;
mod net;
mod player;

use golem_math::{BlockPos, Vec3, Ver, AABB};

use crate::attributes::AttributeMap;
use crate::clip::VisitedSet;
use crate::collision::ColliderBuf;
use crate::fluid::FluidInteraction;
use crate::input::{ClientInput, Input};
use crate::output::Out;
use crate::world::StateId;

pub use net::{calculate_absolute, Relative, TeleportChange};

/// `net.minecraft.world.entity.Pose` (the ones a player can be in).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Pose {
    Standing = 0,
    FallFlying = 1,
    Sleeping = 2,
    Swimming = 3,
    SpinAttack = 4,
    Crouching = 5,
    Dying = 7,
}

/// `GameType`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GameMode {
    Survival,
    Creative,
    Adventure,
    Spectator,
}

/// `EntityDimensions` without attachments.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dimensions {
    pub width: f32,
    pub height: f32,
    pub eye_height: f32,
    pub fixed: bool,
}

impl Dimensions {
    /// `EntityDimensions.scalable(w, h).withEyeHeight(e)`
    pub const fn scalable(width: f32, height: f32, eye_height: f32) -> Dimensions {
        Dimensions { width, height, eye_height, fixed: false }
    }

    /// `EntityDimensions.fixed(w, h).withEyeHeight(e)`
    pub const fn fixed(width: f32, height: f32, eye_height: f32) -> Dimensions {
        Dimensions { width, height, eye_height, fixed: true }
    }

    /// `EntityDimensions.scale(float)`
    #[inline]
    pub fn scale(self, factor: f32) -> Dimensions {
        if !self.fixed && factor != 1.0 {
            Dimensions {
                width: self.width * factor,
                height: self.height * factor,
                eye_height: self.eye_height * factor,
                fixed: false,
            }
        } else {
            self
        }
    }

    /// `EntityDimensions.makeBoundingBox(x, y, z)`
    #[inline]
    pub fn make_bounding_box(self, x: f64, y: f64, z: f64) -> AABB {
        let w = self.width / 2.0f32;
        let h = self.height;
        AABB::new(x - w as f64, y, z - w as f64, x + w as f64, y + h as f64, z + w as f64)
    }
}

/// `Avatar.POSES` / `LivingEntity.SLEEPING_DIMENSIONS`
pub(crate) fn default_dimensions(pose: Pose) -> Dimensions {
    match pose {
        Pose::Standing => Dimensions::scalable(0.6, 1.8, 1.62),
        Pose::Sleeping => Dimensions::fixed(0.2, 0.2, 0.2),
        Pose::FallFlying | Pose::Swimming | Pose::SpinAttack => Dimensions::scalable(0.6, 0.6, 0.4),
        Pose::Crouching => Dimensions::scalable(0.6, 1.5, 1.27),
        Pose::Dying => Dimensions::fixed(0.2, 0.2, 1.62),
    }
}

/// `Abilities`
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Abilities {
    pub invulnerable: bool,
    pub flying: bool,
    pub mayfly: bool,
    pub instabuild: bool,
    pub may_build: bool,
    pub flying_speed: f32,
    pub walking_speed: f32,
}

impl Default for Abilities {
    fn default() -> Self {
        Abilities {
            invulnerable: false,
            flying: false,
            mayfly: false,
            instabuild: false,
            may_build: true,
            flying_speed: 0.05,
            walking_speed: 0.1,
        }
    }
}

/// Mob effects the client's movement code looks at (`hasEffect` / `getAmplifier`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Effect {
    JumpBoost = 0,
    SlowFalling,
    Levitation,
    DolphinsGrace,
    Blindness,
    Weaving,
}

const EFFECT_COUNT: usize = 6;

/// `UseEffects` component of the item in use (`DataComponents.USE_EFFECTS`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UseEffects {
    /// `canSprint()`
    pub can_sprint: bool,
    /// `speedMultiplier()`
    pub speed_multiplier: f32,
}

impl UseEffects {
    /// `UseEffects.DEFAULT`
    pub const DEFAULT: UseEffects = UseEffects { can_sprint: false, speed_multiplier: 0.2 };
}

/// Client options the player code reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options {
    /// `options.autoJump().get()`
    pub auto_jump: bool,
    /// `options.sprintWindow().get()`
    pub sprint_window: i32,
}

impl Default for Options {
    fn default() -> Self {
        Options { auto_jump: false, sprint_window: 7 }
    }
}

/// `Entity.Movement`
#[derive(Clone, Copy, Debug)]
pub(crate) struct Movement {
    pub from: Vec3,
    pub to: Vec3,
    pub axis_dependent_original_movement: Option<Vec3>,
}

/// `MoverType`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoverType {
    SelfMove,
    Player,
    Piston,
    ShulkerBox,
    Shulker,
}

/// Which entity class a simulated body is. [`LocalPlayer`] is the body of the local player, and
/// (because `Entity.move`, collisions, fluids and block effects are the same code for every
/// entity) also of the vehicles the client simulates itself while the player controls them;
/// vanilla's virtual overrides are selected by this.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Body {
    /// `LocalPlayer`
    Player,
    /// `AbstractBoat` (see [`crate::vehicle`])
    Boat,
    /// A `LivingEntity` mount ridden and controlled by the player (see [`crate::vehicle`])
    Mount,
    /// A non-living entity every client ticks itself (falling blocks, items, projectiles, ...)
    /// without being authoritative for it: `Entity` defaults plus [`RemoteTraits`] (see
    /// [`crate::remote`]).
    Remote,
}

/// The per-class overrides of a [`Body::Remote`] entity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RemoteTraits {
    /// `getDefaultGravity()` (`Entity`: 0.0)
    pub gravity: f64,
    /// `getAirDrag()` (`Entity`: 0.98F)
    pub air_drag: f32,
    /// 26.3 `getMoveSimulationType() == SERVER_AND_CLIENT` (`canSimulateMovement()` on the client)
    pub server_and_client: bool,
    /// `entity instanceof FallingBlockEntity` (`PowderSnowBlock.getCollisionShape`)
    pub falling_block: bool,
    /// `isPushedByFluid()` (`Entity`: true)
    pub pushed_by_fluid: bool,
    /// `onAboveBubbleColumn` / `onInsideBubbleColumn` (a body may change it between ticks, e.g.
    /// an arrow stuck in the ground ignores bubble columns)
    pub bubble: BubbleRule,
}

/// Which `onAboveBubbleColumn` / `onInsideBubbleColumn` a [`Body::Remote`] entity has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum BubbleRule {
    /// `Entity.handleOnAboveBubbleColumn` / `handleOnInsideBubbleColumn`: clamped
    #[default]
    Entity,
    /// `Projectile`: `add(0, dragDown ? -0.03 : 0.1)` above, `add(0, dragDown ? -0.03 : 0.06)` and
    /// `resetFallDistance()` inside, unclamped
    Projectile,
    /// Nothing happens (`AbstractArrow` in the ground)
    Ignore,
}

impl Default for RemoteTraits {
    fn default() -> Self {
        RemoteTraits { gravity: 0.0, air_drag: 0.98, server_and_client: false, falling_block: false, pushed_by_fluid: true, bubble: BubbleRule::Entity }
    }
}

/// What the riding player's tick needs to know about its vehicle (`getVehicle()` /
/// `getRootVehicle()` / `getControlledVehicle()`). The integration layer, which owns the other
/// entities, refreshes it whenever the vehicle changes and before every
/// [`LocalPlayer::ride_tick`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VehicleState {
    /// Entity id of `getVehicle()`.
    pub id: i32,
    /// `getRootVehicle().isLocalInstanceAuthoritative()`
    pub authoritative: bool,
    /// `ServerboundMoveVehiclePacket.fromEntity(getRootVehicle())`
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub y_rot: f32,
    pub x_rot: f32,
    pub on_ground: bool,
    /// `getVehicle().canSprint()`
    pub can_sprint: bool,
    /// `jumpableVehicle()`: the controlled vehicle is a `PlayerRideableJumping` that `canJump()`;
    /// the value is its `getJumpCooldown()`.
    pub jump_cooldown: Option<i32>,
    /// `getControlledVehicle() instanceof AbstractBoat`
    pub controls_boat: bool,
    /// `getVehicle()` is an `AbstractBoat` (its `onPassengerTurned` clamps the rider's rotation
    /// around `boat_y_rot`).
    pub boat_y_rot: Option<f32>,
    /// `getVehicle().modifyPassengerFluidInteractionBox(box)`: `Some(maxY of the boat's bounding
    /// box)` when the vehicle is an `AbstractBoat` that is not `isUnderWater()` (the passenger's
    /// fluid box is cut off below the boat's top, or is `null` when the boat is taller).
    pub boat_fluid_clip: Option<f64>,
}

/// Comparable snapshot of the externally observable player state (for differential tests
/// against traces from the real client).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Snapshot {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub dx: f64,
    pub dy: f64,
    pub dz: f64,
    pub y_rot: f32,
    pub x_rot: f32,
    pub on_ground: bool,
    pub horizontal_collision: bool,
    pub vertical_collision: bool,
    pub minor_horizontal_collision: bool,
    /// `DATA_SHARED_FLAGS_ID`
    pub shared_flags: u8,
    pub pose: Pose,
    pub fall_distance: f64,
    pub flying: bool,
    pub in_water: bool,
    pub in_lava: bool,
    pub crouching: bool,
}

/// The simulated local player.
pub struct LocalPlayer {
    pub ver: Ver,
    /// The entity class this body simulates.
    pub body: Body,
    /// Flavour of `java.lang.Math` of the client being emulated (affects elytra flight only).
    pub jvm_math: golem_math::java::JvmMath,
    pub options: Options,
    /// Packets to send, in `connection.send` order. Drained by the integration layer.
    pub out: Vec<Out>,

    // ---- Entity ----
    pub(crate) position: Vec3,
    pub(crate) block_position: BlockPos,
    pub(crate) in_block_state: Option<StateId>,
    pub(crate) delta_movement: Vec3,
    pub(crate) y_rot: f32,
    pub(crate) x_rot: f32,
    pub y_rot_o: f32,
    pub x_rot_o: f32,
    pub xo: f64,
    pub yo: f64,
    pub zo: f64,
    pub(crate) bb: AABB,
    pub(crate) on_ground: bool,
    pub horizontal_collision: bool,
    pub vertical_collision: bool,
    pub vertical_collision_below: bool,
    pub minor_horizontal_collision: bool,
    pub fall_distance: f64,
    pub(crate) stuck_speed_multiplier: Vec3,
    pub no_physics: bool,
    pub first_tick: bool,
    pub(crate) main_supporting_block_pos: Option<BlockPos>,
    pub(crate) on_ground_no_blocks: bool,
    pub(crate) dimensions: Dimensions,
    pub(crate) eye_height: f32,
    pub(crate) pose: Pose,
    /// `DATA_SHARED_FLAGS_ID` (bit 1 shift, 3 sprinting, 4 swimming, 7 fall flying, ...)
    pub(crate) shared_flags: u8,
    /// `DATA_NO_GRAVITY`
    pub no_gravity: bool,
    pub(crate) was_touching_water: bool,
    pub(crate) was_eye_in_water: bool,
    pub(crate) fluid_interaction: FluidInteraction,
    pub(crate) is_in_powder_snow: bool,
    pub(crate) was_in_powder_snow: bool,
    pub(crate) movement_this_tick: Vec<Movement>,
    pub(crate) final_movements_this_tick: Vec<Movement>,
    pub(crate) last_known_position: Option<Vec3>,
    pub(crate) last_known_speed: Vec3,
    pub tick_count: i32,
    pub(crate) removed: bool,

    // ---- LivingEntity ----
    pub(crate) attributes: AttributeMap,
    pub(crate) effects: [Option<i32>; EFFECT_COUNT],
    pub(crate) jumping: bool,
    pub xxa: f32,
    pub yya: f32,
    pub zza: f32,
    pub(crate) no_jump_delay: i32,
    pub(crate) last_climbable_pos: Option<BlockPos>,
    pub(crate) fall_fly_ticks: i32,
    pub(crate) health: f32,
    pub(crate) death_time: i32,
    pub(crate) sleeping_pos: Option<BlockPos>,
    /// `DATA_LIVING_ENTITY_FLAGS` bit 4 (riptide spin attack)
    pub(crate) auto_spin_attack: bool,
    pub(crate) auto_spin_attack_ticks: i32,
    /// Any equipped item passes `LivingEntity.canGlideUsing` (elytra that is not about to break).
    pub can_glide_equipment: bool,
    /// `getItemBySlot(FEET).is(Items.LEATHER_BOOTS)`
    pub leather_boots: bool,
    pub(crate) use_effects: UseEffects,

    // ---- Player ----
    pub(crate) abilities: Abilities,
    pub(crate) jump_trigger_time: i32,
    pub(crate) was_underwater: bool,
    /// `MultiPlayerGameMode.localPlayerMode` (drives abilities and the spectator checks in
    /// `LocalPlayer.aiStep`).
    pub(crate) game_mode: GameMode,
    /// `PlayerInfo.getGameMode()` of the player's own tab list entry (`Player.isSpectator()`).
    pub(crate) info_game_mode: GameMode,
    /// `FoodData.getFoodLevel()`
    pub food_level: i32,

    // ---- LocalPlayer ----
    pub(crate) x_last: f64,
    pub(crate) y_last: f64,
    pub(crate) z_last: f64,
    pub(crate) y_rot_last: f32,
    pub(crate) x_rot_last: f32,
    pub(crate) last_on_ground: bool,
    pub(crate) last_horizontal_collision: bool,
    pub(crate) crouching: bool,
    pub(crate) was_sprinting: bool,
    pub(crate) position_reminder: i32,
    pub(crate) input: ClientInput,
    pub(crate) last_sent_input: Input,
    pub(crate) sprint_trigger_time: i32,
    pub(crate) auto_jump_enabled: bool,
    pub(crate) auto_jump_time: i32,
    pub(crate) was_fall_flying: bool,
    pub(crate) started_using_item: bool,
    /// Current `KeyMapping.isDown()` values, read by `KeyboardInput.tick`.
    pub keys: Input,
    /// `connection.hasClientLoaded()`
    pub client_loaded: bool,
    /// `minecraft.getCameraEntity() == player`
    pub controlled_camera: bool,
    /// The vehicle being ridden (`None` = `!isPassenger()`).
    pub vehicle: Option<VehicleState>,
    /// `handsBusy` (rowing a boat)
    pub hands_busy: bool,
    pub(crate) jump_riding_ticks: i32,
    pub(crate) jump_riding_scale: f32,
    /// `AbstractBoat.lastYd` while this body is a boat (written by `checkFallDamage` inside `move`).
    pub(crate) boat_last_yd: f64,
    /// `LivingEntity.yHeadRot` (what `LocalPlayer.getViewYRot` returns while riding).
    pub y_head_rot: f32,
    /// Class facts of a [`Body::Mount`] (see [`crate::vehicle::MountTraits`]).
    pub mount: crate::vehicle::MountTraits,
    /// [`Body::Remote`]: the entity class's overrides.
    pub remote: RemoteTraits,
    /// `jumpableVehicle.onPlayerJump(power)` calls made by the last tick, for the integration
    /// layer to deliver to the vehicle.
    pub ride_jump: Option<i32>,

    // ---- scratch (no per-tick allocation once warm) ----
    pub(crate) colliders: ColliderBuf,
    pub(crate) entity_boxes: Vec<AABB>,
    pub(crate) entity_boxes2: Vec<AABB>,
    pub(crate) step_heights: Vec<f32>,
    pub(crate) visited: VisitedSet,
    pub(crate) visited_blocks: VisitedSet,
}

impl LocalPlayer {
    /// A freshly constructed player (`new LocalPlayer(...)` with the given carried-over
    /// `lastSentInput` / `wasSprinting`), at the origin.
    pub fn new(ver: Ver) -> LocalPlayer {
        let dimensions = default_dimensions(Pose::Standing);
        let mut p = LocalPlayer {
            ver,
            body: Body::Player,
            jvm_math: golem_math::java::JvmMath::default(),
            options: Options::default(),
            out: Vec::with_capacity(8),
            position: Vec3::ZERO,
            block_position: BlockPos::ZERO,
            in_block_state: None,
            delta_movement: Vec3::ZERO,
            y_rot: 0.0,
            x_rot: 0.0,
            y_rot_o: 0.0,
            x_rot_o: 0.0,
            xo: 0.0,
            yo: 0.0,
            zo: 0.0,
            bb: dimensions.make_bounding_box(0.0, 0.0, 0.0),
            on_ground: false,
            horizontal_collision: false,
            vertical_collision: false,
            vertical_collision_below: false,
            minor_horizontal_collision: false,
            fall_distance: 0.0,
            stuck_speed_multiplier: Vec3::ZERO,
            no_physics: false,
            first_tick: true,
            main_supporting_block_pos: None,
            on_ground_no_blocks: false,
            dimensions,
            eye_height: dimensions.eye_height,
            pose: Pose::Standing,
            shared_flags: 0,
            no_gravity: false,
            was_touching_water: false,
            was_eye_in_water: false,
            fluid_interaction: FluidInteraction::default(),
            is_in_powder_snow: false,
            was_in_powder_snow: false,
            movement_this_tick: Vec::with_capacity(4),
            final_movements_this_tick: Vec::with_capacity(4),
            last_known_position: None,
            last_known_speed: Vec3::ZERO,
            tick_count: 0,
            removed: false,
            attributes: AttributeMap::default(),
            effects: [None; EFFECT_COUNT],
            jumping: false,
            xxa: 0.0,
            yya: 0.0,
            zza: 0.0,
            no_jump_delay: 0,
            last_climbable_pos: None,
            fall_fly_ticks: 0,
            health: 20.0,
            death_time: 0,
            sleeping_pos: None,
            auto_spin_attack: false,
            auto_spin_attack_ticks: 0,
            can_glide_equipment: false,
            leather_boots: false,
            use_effects: UseEffects::DEFAULT,
            abilities: Abilities::default(),
            jump_trigger_time: 0,
            was_underwater: false,
            game_mode: GameMode::Survival,
            info_game_mode: GameMode::Survival,
            food_level: 20,
            x_last: 0.0,
            y_last: 0.0,
            z_last: 0.0,
            y_rot_last: 0.0,
            x_rot_last: 0.0,
            last_on_ground: false,
            last_horizontal_collision: false,
            crouching: false,
            was_sprinting: false,
            position_reminder: 0,
            input: ClientInput::default(),
            last_sent_input: Input::EMPTY,
            sprint_trigger_time: 0,
            auto_jump_enabled: true,
            auto_jump_time: 0,
            was_fall_flying: false,
            started_using_item: false,
            keys: Input::EMPTY,
            client_loaded: true,
            controlled_camera: true,
            vehicle: None,
            hands_busy: false,
            jump_riding_ticks: 0,
            jump_riding_scale: 0.0,
            boat_last_yd: 0.0,
            y_head_rot: 0.0,
            mount: crate::vehicle::MountTraits::default(),
            remote: RemoteTraits::default(),
            ride_jump: None,
            colliders: ColliderBuf::default(),
            entity_boxes: Vec::new(),
            entity_boxes2: Vec::new(),
            step_heights: Vec::new(),
            visited: VisitedSet::default(),
            visited_blocks: VisitedSet::default(),
        };
        p.attributes.clear_updates();
        // One-time global initialisation, so that ticking never allocates.
        let _ = crate::collision::static_shapes();
        p
    }

    /// A body for a client-simulated vehicle of the given class with its `EntityType` dimensions.
    pub fn new_body(ver: Ver, body: Body, dimensions: Dimensions) -> LocalPlayer {
        let mut p = LocalPlayer::new(ver);
        p.body = body;
        p.dimensions = dimensions;
        p.eye_height = dimensions.eye_height;
        p.bb = dimensions.make_bounding_box(0.0, 0.0, 0.0);
        p
    }

    /// State for comparison against real-client traces.
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            x: self.position.x,
            y: self.position.y,
            z: self.position.z,
            dx: self.delta_movement.x,
            dy: self.delta_movement.y,
            dz: self.delta_movement.z,
            y_rot: self.y_rot,
            x_rot: self.x_rot,
            on_ground: self.on_ground,
            horizontal_collision: self.horizontal_collision,
            vertical_collision: self.vertical_collision,
            minor_horizontal_collision: self.minor_horizontal_collision,
            shared_flags: self.shared_flags,
            pose: self.pose,
            fall_distance: self.fall_distance,
            flying: self.abilities.flying,
            in_water: self.was_touching_water,
            in_lava: self.is_in_lava(),
            crouching: self.crouching,
        }
    }

    // ---- plain accessors ----

    #[inline(always)]
    pub fn position(&self) -> Vec3 {
        self.position
    }

    #[inline(always)]
    pub fn get_x(&self) -> f64 {
        self.position.x
    }

    #[inline(always)]
    pub fn get_y(&self) -> f64 {
        self.position.y
    }

    #[inline(always)]
    pub fn get_z(&self) -> f64 {
        self.position.z
    }

    #[inline(always)]
    pub fn block_position(&self) -> BlockPos {
        self.block_position
    }

    #[inline(always)]
    pub fn get_delta_movement(&self) -> Vec3 {
        self.delta_movement
    }

    #[inline(always)]
    pub fn get_y_rot(&self) -> f32 {
        self.y_rot
    }

    #[inline(always)]
    pub fn get_x_rot(&self) -> f32 {
        self.x_rot
    }

    #[inline(always)]
    pub fn set_y_rot(&mut self, y_rot: f32) {
        // Entity.setYRot ignores non-finite values
        if y_rot.is_finite() {
            self.y_rot = y_rot;
        }
    }

    #[inline(always)]
    pub fn set_x_rot(&mut self, x_rot: f32) {
        // Entity.setXRot: Math.clamp(xRot % 360.0F, -90.0F, 90.0F), ignoring non-finite values
        if x_rot.is_finite() {
            self.x_rot = golem_math::java::minf(golem_math::java::maxf(x_rot % 360.0f32, -90.0), 90.0);
        }
    }

    #[inline(always)]
    pub fn get_bounding_box(&self) -> AABB {
        self.bb
    }

    #[inline(always)]
    pub fn on_ground(&self) -> bool {
        self.on_ground
    }

    #[inline(always)]
    pub fn pose(&self) -> Pose {
        self.pose
    }

    #[inline(always)]
    pub fn abilities(&self) -> &Abilities {
        &self.abilities
    }

    #[inline(always)]
    pub fn game_mode(&self) -> GameMode {
        self.game_mode
    }

    #[inline(always)]
    pub fn attributes(&self) -> &AttributeMap {
        &self.attributes
    }

    /// `KeyboardInput` state after the last `input.tick()`.
    #[inline(always)]
    pub fn input(&self) -> &ClientInput {
        &self.input
    }

    /// `hasEffect(effect)`
    #[inline(always)]
    pub fn has_effect(&self, e: Effect) -> bool {
        self.effects[e as usize].is_some()
    }

    /// `getEffect(effect).getAmplifier()`
    #[inline(always)]
    pub fn effect_amplifier(&self, e: Effect) -> Option<i32> {
        self.effects[e as usize]
    }
}
