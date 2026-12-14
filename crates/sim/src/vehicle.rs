//! Vehicles the client simulates itself while the local player controls them
//! (`Entity.isLocalInstanceAuthoritative()`): ports of `AbstractBoat` and of the ridden-mob path
//! of `LivingEntity` / `AbstractHorse`. A vehicle's body is a [`LocalPlayer`] with
//! [`Body::Boat`] / [`Body::Mount`]: `Entity.move`, collisions, fluids and block effects are the
//! same code as for the player.

use golem_math::shapes::{self, BooleanOp, VoxelShape};
use golem_math::{mth, BlockPos, Vec3, AABB};

use crate::collision;
use crate::fluid;
use crate::player::{Body, LocalPlayer, MoverType};
use crate::world::{flags, BlockKind, FluidKind, World};

/// `AbstractBoat.Status`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoatStatus {
    InWater,
    UnderWater,
    UnderFlowingWater,
    OnLand,
    InAir,
}

/// The `AbstractBoat` fields that outlive a tick. Every boat has one (the status is tracked for
/// boats nobody steers too, exactly as vanilla does).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoatState {
    pub status: Option<BoatStatus>,
    pub old_status: Option<BoatStatus>,
    pub water_level: f64,
    pub land_friction: f32,
    pub last_yd: f64,
    pub out_of_control_ticks: f32,
    pub delta_rotation: f32,
    pub input_left: bool,
    pub input_right: bool,
    pub input_up: bool,
    pub input_down: bool,
    /// `DATA_ID_PADDLE_LEFT` / `DATA_ID_PADDLE_RIGHT`
    pub paddle_left: bool,
    pub paddle_right: bool,
}

impl Default for BoatState {
    fn default() -> Self {
        BoatState {
            status: None,
            old_status: None,
            water_level: 0.0,
            land_friction: 0.0,
            last_yd: 0.0,
            out_of_control_ticks: 0.0,
            delta_rotation: 0.0,
            input_left: false,
            input_right: false,
            input_up: false,
            input_down: false,
            paddle_left: false,
            paddle_right: false,
        }
    }
}

/// `fluidState.getHeight(level, pos)` if the fluid is water.
#[inline]
fn water_height<W: World>(w: &W, pos: BlockPos) -> Option<f32> {
    let f = w.fluid_state(pos);
    (f.kind == FluidKind::Water).then(|| fluid::fluid_height(w, f, pos))
}

impl BoatState {
    /// The head of `AbstractBoat.tick()`: `oldStatus = status; status = getStatus();` and the
    /// out-of-control counter. `bb` is the boat's bounding box.
    pub fn tick_status<W: World>(&mut self, w: &W, bb: &AABB) {
        self.old_status = self.status;
        self.status = Some(self.get_status(w, bb));
        if self.status != Some(BoatStatus::UnderWater) && self.status != Some(BoatStatus::UnderFlowingWater) {
            self.out_of_control_ticks = 0.0;
        } else {
            self.out_of_control_ticks += 1.0;
        }
    }

    /// `AbstractBoat.setInput(left, right, up, down)`
    pub fn set_input(&mut self, left: bool, right: bool, up: bool, down: bool) {
        self.input_left = left;
        self.input_right = right;
        self.input_up = up;
        self.input_down = down;
    }

    /// `AbstractBoat.getStatus()`
    fn get_status<W: World>(&mut self, w: &W, bb: &AABB) -> BoatStatus {
        if let Some(water_status) = Self::is_underwater(w, bb) {
            self.water_level = bb.max_y;
            water_status
        } else if self.check_in_water(w, bb) {
            BoatStatus::InWater
        } else {
            let friction = Self::get_ground_friction(w, bb);
            if friction > 0.0 {
                self.land_friction = friction;
                BoatStatus::OnLand
            } else {
                BoatStatus::InAir
            }
        }
    }

    /// `AbstractBoat.isUnderwater()`
    fn is_underwater<W: World>(w: &W, aabb: &AABB) -> Option<BoatStatus> {
        let max_y = aabb.max_y + 0.001;
        let (x0, x1) = (mth::floor(aabb.min_x), mth::ceil(aabb.max_x));
        let (y0, y1) = (mth::floor(aabb.max_y), mth::ceil(max_y));
        let (z0, z1) = (mth::floor(aabb.min_z), mth::ceil(aabb.max_z));
        let mut under_water = false;
        for x in x0..x1 {
            for y in y0..y1 {
                for z in z0..z1 {
                    let pos = BlockPos::new(x, y, z);
                    let f = w.fluid_state(pos);
                    if f.kind == FluidKind::Water && max_y < (pos.y as f32 + fluid::fluid_height(w, f, pos)) as f64 {
                        if !f.is_source() {
                            return Some(BoatStatus::UnderFlowingWater);
                        }
                        under_water = true;
                    }
                }
            }
        }
        under_water.then_some(BoatStatus::UnderWater)
    }

    /// `AbstractBoat.checkInWater()`
    fn check_in_water<W: World>(&mut self, w: &W, bb: &AABB) -> bool {
        let (min_x, max_x) = (mth::floor(bb.min_x), mth::ceil(bb.max_x));
        let (min_y, max_y) = (mth::floor(bb.min_y), mth::ceil(bb.min_y + 0.001));
        let (min_z, max_z) = (mth::floor(bb.min_z), mth::ceil(bb.max_z));
        let mut in_water = false;
        self.water_level = -f64::MAX;
        for x in min_x..max_x {
            for y in min_y..max_y {
                for z in min_z..max_z {
                    if let Some(h) = water_height(w, BlockPos::new(x, y, z)) {
                        let height = y as f32 + h;
                        self.water_level = golem_math::java::max(height as f64, self.water_level);
                        in_water |= bb.min_y < height as f64;
                    }
                }
            }
        }
        in_water
    }

    /// `AbstractBoat.getGroundFriction()` (NaN when nothing is underneath, as in vanilla: 0/0).
    fn get_ground_friction<W: World>(w: &W, bb: &AABB) -> f32 {
        let bx = AABB::new(bb.min_x, bb.min_y - 0.001, bb.min_z, bb.max_x, bb.min_y, bb.max_z);
        let (x0, x1) = (mth::floor(bx.min_x) - 1, mth::ceil(bx.max_x) + 1);
        let (y0, y1) = (mth::floor(bx.min_y) - 1, mth::ceil(bx.max_y) + 1);
        let (z0, z1) = (mth::floor(bx.min_z) - 1, mth::ceil(bx.max_z) + 1);
        let boat_shape = VoxelShape::create_aabb(&bx);
        let mut friction = 0.0f32;
        let mut count = 0i32;
        for x in x0..x1 {
            for z in z0..z1 {
                let edges = (if x != x0 && x != x1 - 1 { 0 } else { 1 }) + (if z != z0 && z != z1 - 1 { 0 } else { 1 });
                if edges != 2 {
                    for y in y0..y1 {
                        if edges <= 0 || y != y0 && y != y1 - 1 {
                            let pos = BlockPos::new(x, y, z);
                            let state = w.block_state(pos);
                            let props = w.props(state);
                            if props.is_air() || props.has(flags::LILY_PAD) {
                                continue;
                            }
                            // blockState.getCollisionShape(level, pos) with an empty context
                            if props.kind == BlockKind::PowderSnow {
                                continue;
                            }
                            let shape = collision::block_collision_shape(w, state, props, pos);
                            if shape.is_empty() {
                                continue;
                            }
                            let placed = collision::place_shape(shape, props, pos);
                            if shapes::join_is_not_empty(placed, boat_shape.view(), BooleanOp::And) {
                                friction += props.friction;
                                count += 1;
                            }
                        }
                    }
                }
            }
        }
        friction / count as f32
    }
}

/// What `AbstractBoat.tick()` needs to know about the boat's passengers.
#[derive(Clone, Copy, Debug)]
pub struct BoatRiders {
    /// `isVehicle()`
    pub is_vehicle: bool,
    /// `getFirstPassenger() instanceof Player`
    pub first_is_player: bool,
    /// `getControllingPassenger() instanceof Player`
    pub controller_is_player: bool,
    /// `getControllingPassenger() != null`
    pub has_controller: bool,
}

impl LocalPlayer {
    /// `super.tick()` inside `AbstractBoat.tick()`: `Entity.baseTick()`.
    pub fn boat_base_tick<W: World>(&mut self, w: &W) {
        debug_assert!(self.body == Body::Boat);
        self.entity_base_tick(w);
    }

    /// The authoritative branch of `AbstractBoat.tick()` after the interpolation step:
    /// `floatBoat()`, `controlBoat()`, then `move(SELF, deltaMovement)`. Returns the paddle
    /// state for the `ServerboundPaddleBoatPacket` vanilla sends between control and move.
    pub fn boat_float_and_control<W: World>(&mut self, w: &W, b: &mut BoatState, riders: BoatRiders) -> (bool, bool) {
        debug_assert!(self.body == Body::Boat);
        self.boat_last_yd = b.last_yd;
        if !riders.first_is_player {
            // setPaddleState(false, false)
            b.paddle_left = false;
            b.paddle_right = false;
        }
        self.float_boat(w, b, riders);
        self.control_boat(b, riders);
        // getPaddleState(side): the data flag && getControllingPassenger() != null
        (b.paddle_left && riders.has_controller, b.paddle_right && riders.has_controller)
    }

    /// `this.move(MoverType.SELF, this.getDeltaMovement())` of the authoritative branch.
    pub fn boat_move<W: World>(&mut self, w: &W, b: &mut BoatState) {
        self.boat_last_yd = b.last_yd;
        let delta = self.get_delta_movement();
        self.entity_move(w, MoverType::SelfMove, delta);
        b.last_yd = self.boat_last_yd;
    }

    /// The two `applyEffectsFromBlocks()` calls of `AbstractBoat.tick()`.
    pub fn boat_apply_effects_from_blocks<W: World>(&mut self, w: &W) {
        self.apply_effects_from_blocks(w);
        self.apply_effects_from_blocks(w);
    }

    /// `AbstractBoat.getWaterLevelAbove()`
    fn get_water_level_above<W: World>(&self, w: &W, last_yd: f64) -> f32 {
        let aabb = self.get_bounding_box();
        let (min_x, max_x) = (mth::floor(aabb.min_x), mth::ceil(aabb.max_x));
        let (min_y, max_y) = (mth::floor(aabb.max_y), mth::ceil(aabb.max_y - last_yd));
        let (min_z, max_z) = (mth::floor(aabb.min_z), mth::ceil(aabb.max_z));
        let mut last_pos_y = 0;
        'outer: for y in min_y..max_y {
            let mut block_height = 0.0f32;
            for x in min_x..max_x {
                for z in min_z..max_z {
                    last_pos_y = y;
                    if let Some(h) = water_height(w, BlockPos::new(x, y, z)) {
                        block_height = golem_math::java::maxf(block_height, h);
                    }
                    if block_height >= 1.0 {
                        continue 'outer;
                    }
                }
            }
            if block_height < 1.0 {
                return last_pos_y as f32 + block_height;
            }
        }
        (max_y + 1) as f32
    }

    /// `AbstractBoat.floatBoat()`
    fn float_boat<W: World>(&mut self, w: &W, b: &mut BoatState, riders: BoatRiders) {
        let mut vspeed = -self.get_gravity();
        let mut buoyancy = 0.0f64;
        let mut inv_friction = 0.05f32;
        if b.old_status == Some(BoatStatus::InAir) && b.status != Some(BoatStatus::InAir) && b.status != Some(BoatStatus::OnLand) {
            // this.waterLevel = this.getY(1.0)
            b.water_level = self.get_y() + self.get_bb_height() as f64 * 1.0;
            let target_y = (self.get_water_level_above(w, b.last_yd) - self.get_bb_height()) as f64 + 0.101;
            let bx = self.get_bounding_box().move_by(0.0, target_y - self.get_y(), 0.0);
            if self.no_collision(w, &bx) {
                self.set_pos(self.get_x(), target_y, self.get_z());
                self.set_delta_movement(self.get_delta_movement().multiply(1.0, 0.0, 1.0));
                b.last_yd = 0.0;
            }
            b.status = Some(BoatStatus::InWater);
        } else {
            match b.status {
                Some(BoatStatus::InWater) => {
                    buoyancy = (b.water_level - self.get_y()) / self.get_bb_height() as f64;
                    inv_friction = 0.9;
                }
                Some(BoatStatus::UnderFlowingWater) => {
                    vspeed = -7.0E-4;
                    inv_friction = 0.9;
                }
                Some(BoatStatus::UnderWater) => {
                    buoyancy = 0.01f32 as f64;
                    inv_friction = 0.45;
                }
                Some(BoatStatus::InAir) => inv_friction = 0.9,
                Some(BoatStatus::OnLand) => {
                    inv_friction = b.land_friction;
                    if riders.controller_is_player {
                        b.land_friction /= 2.0;
                    }
                }
                None => {}
            }
            let movement = self.get_delta_movement();
            self.set_delta_movement(Vec3::new(movement.x * inv_friction as f64, movement.y + vspeed, movement.z * inv_friction as f64));
            b.delta_rotation *= inv_friction;
            if buoyancy > 0.0 {
                let d = self.get_delta_movement();
                // getDefaultGravity() / 0.65
                self.set_delta_movement(Vec3::new(d.x, (d.y + buoyancy * (0.04 / 0.65)) * 0.75, d.z));
            }
        }
    }

    /// `AbstractBoat.controlBoat()`
    fn control_boat(&mut self, b: &mut BoatState, riders: BoatRiders) {
        if !riders.is_vehicle {
            return;
        }
        let mut acceleration = 0.0f32;
        if b.input_left {
            b.delta_rotation -= 1.0;
        }
        if b.input_right {
            b.delta_rotation += 1.0;
        }
        if b.input_right != b.input_left && !b.input_up && !b.input_down {
            acceleration += 0.005f32;
        }
        self.set_y_rot(self.get_y_rot() + b.delta_rotation);
        if b.input_up {
            acceleration += 0.04f32;
        }
        if b.input_down {
            acceleration -= 0.005f32;
        }
        let y_rot = self.get_y_rot();
        let dx = mth::sinf(-y_rot * mth::DEG_TO_RAD) * acceleration;
        let dz = mth::cosf(y_rot * mth::DEG_TO_RAD) * acceleration;
        self.set_delta_movement(self.get_delta_movement().add(dx as f64, 0.0, dz as f64));
        // setPaddleState(inputRight && !inputLeft || inputUp, inputLeft && !inputRight || inputUp)
        b.paddle_left = b.input_right && !b.input_left || b.input_up;
        b.paddle_right = b.input_left && !b.input_right || b.input_up;
    }
}

// ----------------------------------------------------------------------
// Living mounts (`Body::Mount`): AbstractHorse
// ----------------------------------------------------------------------

/// Class facts of a client-simulated mount ([`Body::Mount`]) that the shared movement code reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MountTraits {
    /// `getWaterSlowDown()`: 0.8F (`SkeletonHorse`: 0.96F)
    pub water_slow_down: f32,
    /// `is(EntityTypeTags.CAN_FLOAT_WHILE_RIDDEN)`
    pub float_while_ridden: bool,
    /// `isVehicle()`
    pub is_vehicle: bool,
    /// `LivingEntity.speed` as `travelRidden` sets it (`setSpeed(getRiddenSpeed(controller))`),
    /// which `getSpeed()` returns while the mount travels.
    pub ridden_speed: f32,
    /// `canStandOnFluid(lava)` (Strider)
    pub stands_on_lava: bool,
}

impl Default for MountTraits {
    fn default() -> Self {
        MountTraits { water_slow_down: 0.8, float_while_ridden: false, is_vehicle: false, ridden_speed: 0.0, stands_on_lava: false }
    }
}

/// Which ridden-mob class a [`Body::Mount`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MountKind {
    /// `AbstractHorse` (horse, donkey, mule, skeleton / zombie horse, llamas)
    Horse,
    /// `Pig` steered with a carrot on a stick (`ItemBasedSteering`)
    Pig,
    /// `Camel` (an `AbstractHorse` that dashes instead of jumping, and sits)
    Camel,
    /// `Strider` steered with a warped fungus on a stick; walks on lava
    Strider,
    /// `HappyGhast` wearing a harness: flies where the rider looks (`travelFlying`)
    HappyGhast,
}

/// `WalkAnimationState` (client side; the strider's rider bobs with it).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WalkAnimation {
    pub speed_old: f32,
    pub speed: f32,
    pub position: f32,
    pub position_scale: f32,
}

impl Default for WalkAnimation {
    fn default() -> Self {
        WalkAnimation { speed_old: 0.0, speed: 0.0, position: 0.0, position_scale: 1.0 }
    }
}

impl WalkAnimation {
    /// `update(targetSpeed, factor, positionScale)`
    pub fn update(&mut self, target_speed: f32, factor: f32, position_scale: f32) {
        self.speed_old = self.speed;
        self.speed += (target_speed - self.speed) * factor;
        self.position += self.speed;
        self.position_scale = position_scale;
    }

    /// `stop()`
    pub fn stop(&mut self) {
        self.speed_old = 0.0;
        self.speed = 0.0;
        self.position = 0.0;
    }

    /// `position()`
    pub fn position(&self) -> f32 {
        self.position * self.position_scale
    }

    /// `LivingEntity.calculateEntityAnimation(useY)` → `updateWalkAnimation(distance)` with the
    /// default `LivingEntity.updateWalkAnimation`.
    pub fn calculate(&mut self, dx: f64, dy: f64, dz: f64, use_y: bool, moving: bool, baby: bool) {
        let distance = mth::length3(dx, if use_y { dy } else { 0.0 }, dz) as f32;
        if moving {
            let target_speed = golem_math::java::minf(distance * 4.0f32, 1.0);
            self.update(target_speed, 0.4f32, if baby { 3.0 } else { 1.0 });
        } else {
            self.stop();
        }
    }
}

/// `ItemBasedSteering` (pig, strider): the boost a carrot / fungus on a stick starts.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Steering {
    pub boosting: bool,
    pub boost_time: i32,
}

impl Steering {
    /// `onSynced()` (the client's reaction to `DATA_BOOST_TIME`)
    pub fn on_synced(&mut self) {
        self.boosting = true;
        self.boost_time = 0;
    }

    /// `tickBoost()`; `total` is `DATA_BOOST_TIME`
    pub fn tick_boost(&mut self, total: i32) {
        if self.boosting {
            let t = self.boost_time;
            self.boost_time += 1;
            if t > total {
                self.boosting = false;
            }
        }
    }

    /// `boostFactor()`
    pub fn boost_factor(&self, total: i32) -> f32 {
        if self.boosting {
            1.0f32 + 1.15f32 * mth::sinf(self.boost_time as f32 / total as f32 * std::f32::consts::PI)
        } else {
            1.0
        }
    }
}

/// `AbstractHorse.DATA_ID_FLAGS` bit of `isEating()`
pub const HORSE_FLAG_EATING: u8 = 16;
/// `AbstractHorse.DATA_ID_FLAGS` bit of `isStanding()`
pub const HORSE_FLAG_STANDING: u8 = 32;

/// The `AbstractHorse` fields that outlive a tick (every horse has one; the stand animation
/// moves its riders).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HorseState {
    pub player_jump_pending_scale: f32,
    pub allow_stand_sliding: bool,
    pub stand_counter: i32,
    pub stand_anim: f32,
    pub stand_anim_o: f32,
    /// `Camel.dashCooldown` (`getJumpCooldown()`)
    pub dash_cooldown: i32,
    /// `LivingEntity.walkAnimation` (tracked for striders)
    pub walk: WalkAnimation,
}

/// What the controlling player contributes to its mount's tick: `controller.xxa`, `zza`,
/// `getYRot()`, `getXRot()` as they are when the mount ticks (before the player's own tick).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RiderInput {
    pub xxa: f32,
    pub zza: f32,
    pub y_rot: f32,
    pub x_rot: f32,
    /// `controller.isSprinting()`
    pub sprinting: bool,
    /// `controller.isJumping()`
    pub jumping: bool,
}

/// The per-tick facts of an `AbstractHorse` the client simulates.
#[derive(Clone, Copy, Debug)]
pub struct HorseTick {
    /// `DATA_ID_FLAGS` (entity data; updated in place)
    pub flags: u8,
    /// `isSaddled()`
    pub saddled: bool,
    /// `isAlive()`
    pub alive: bool,
    /// `getControllingPassenger() instanceof Player`: its input
    pub rider: Option<RiderInput>,
    pub kind: MountKind,
    /// `ItemBasedSteering` state and `DATA_BOOST_TIME` (pig); updated in place
    pub steering: Steering,
    pub boost_time_total: i32,
    /// Camel: `refuseToMove()` (`isCamelSitting() || isInPoseTransition()`) and
    /// `isCamelSitting() && !isInPoseTransition()`, as of the start of the tick
    pub camel_refuse_to_move: bool,
    pub camel_sitting_still: bool,
    /// Camel: `standUp()` was called (the integration layer updates the pose data)
    pub camel_stood_up: bool,
    /// Camel: `DASH` (entity data; updated in place)
    pub camel_dashing: bool,
    /// Strider: `DATA_SUFFOCATING` (updated in place) and `isNoAi()`
    pub strider_suffocating: bool,
    pub no_ai: bool,
    /// `isBaby()`
    pub baby: bool,
    /// Out: `yBodyRot` / `yHeadRot` when `tickRidden` set them to something other than `getYRot()`
    /// (HappyGhast: the turned yaw before `setRot`'s `% 360`)
    pub body_rot: Option<f32>,
}

/// `PlayerRideableJumping.getPlayerJumpPendingScale(jumpAmount)`
pub fn player_jump_pending_scale(jump_amount: i32) -> f32 {
    if jump_amount >= 90 {
        1.0
    } else {
        0.4f32 + 0.4f32 * jump_amount as f32 / 90.0f32
    }
}

impl HorseState {
    /// `AbstractHorse.setStanding(ticks)`
    fn set_standing(&mut self, flags: &mut u8, ticks: i32) {
        // setEating(false)
        *flags &= !HORSE_FLAG_EATING;
        *flags |= HORSE_FLAG_STANDING;
        self.stand_counter = ticks;
    }

    /// `AbstractHorse.clearStanding()`
    pub fn clear_standing(&mut self, flags: &mut u8) {
        *flags &= !HORSE_FLAG_STANDING;
        self.stand_counter = 0;
    }

    /// `AbstractHorse.standIfPossible()` on the client: `canPerformRearing() && isEffectiveAi()`.
    pub fn stand_if_possible(&mut self, flags: &mut u8, can_perform_rearing: bool, effective_ai: bool) {
        if can_perform_rearing && effective_ai {
            self.set_standing(flags, 20);
        }
    }

    /// `AbstractHorse.onPlayerJump(jumpAmount)`
    pub fn on_player_jump(&mut self, flags: &mut u8, saddled: bool, mut jump_amount: i32, can_perform_rearing: bool, effective_ai: bool) {
        if saddled {
            if jump_amount < 0 {
                jump_amount = 0;
            } else {
                self.allow_stand_sliding = true;
                self.stand_if_possible(flags, can_perform_rearing, effective_ai);
            }
            self.player_jump_pending_scale = player_jump_pending_scale(jump_amount);
        }
    }

    /// The part of `AbstractHorse.tick()` after `super.tick()` that movement depends on (the
    /// stand counter and the stand animation, which moves riders). Runs for every horse.
    pub fn tick_tail(&mut self, flags: &mut u8) {
        // mouthCounter: only ever set on the server
        if self.stand_counter > 0 {
            self.stand_counter -= 1;
            if self.stand_counter <= 0 {
                self.clear_standing(flags);
            }
        }
        // tailCounter, sprintCounter, eatAnim: render state
        self.stand_anim_o = self.stand_anim;
        if *flags & HORSE_FLAG_STANDING != 0 {
            self.stand_anim += (1.0f32 - self.stand_anim) * 0.4f32 + 0.05f32;
            if self.stand_anim > 1.0 {
                self.stand_anim = 1.0;
            }
        } else {
            self.allow_stand_sliding = false;
            let s = self.stand_anim;
            self.stand_anim += (0.8f32 * s * s * s - s) * 0.6f32 - 0.05f32;
            if self.stand_anim < 0.0 {
                self.stand_anim = 0.0;
            }
        }
        // mouthAnim: render state
    }
}

impl LocalPlayer {
    /// `super.tick()` → `baseTick()` inside `AbstractHorse.tick()` (`LivingEntity.baseTick`).
    pub fn mount_base_tick<W: World>(&mut self, w: &W) {
        debug_assert!(self.body == Body::Mount);
        self.living_base_tick(w);
    }

    /// The rest of `AbstractHorse.tick()` for a horse the local player controls, after the
    /// interpolation step at the head of `LivingEntity.aiStep()` (the integration layer, which
    /// owns the entity's interpolation, runs that between [`Self::mount_base_tick`] and this).
    pub fn horse_tick<W: World>(&mut self, w: &W, h: &mut HorseState, t: &mut HorseTick) {
        debug_assert!(self.body == Body::Mount);
        // ---- LivingEntity.aiStep() ----
        if self.no_jump_delay > 0 {
            self.no_jump_delay -= 1;
        }
        let movement = self.delta_movement;
        let (mut dx, mut dy, mut dz) = (movement.x, movement.y, movement.z);
        // not a player: per-axis thresholds
        if movement.x.abs() < 0.003 {
            dx = 0.0;
        }
        if movement.z.abs() < 0.003 {
            dz = 0.0;
        }
        if movement.y.abs() < 0.003 {
            dy = 0.0;
        }
        self.set_delta_movement3(dx, dy, dz);
        // applyInput()
        self.xxa *= 0.98f32;
        self.zza *= 0.98f32;
        // AbstractHorse.isImmobile(): super.isImmobile() && isVehicle() && isSaddled() || isEating() || isStanding()
        // (LivingEntity.isImmobile(): isDeadOrDying())
        let immobile = match t.kind {
            MountKind::Horse | MountKind::Camel => {
                !t.alive && self.mount.is_vehicle && t.saddled || t.flags & HORSE_FLAG_EATING != 0 || t.flags & HORSE_FLAG_STANDING != 0
            }
            MountKind::Pig | MountKind::Strider | MountKind::HappyGhast => !t.alive,
        };
        if immobile {
            self.jumping = false;
            self.xxa = 0.0;
            self.zza = 0.0;
        }
        // serverAiStep() is server side; a horse's `jumping` is only ever set by its AI
        self.no_jump_delay = 0;
        // input = (xxa, yya, zza): AbstractHorse.getRiddenInput ignores it
        if self.has_effect(crate::player::Effect::SlowFalling) || self.has_effect(crate::player::Effect::Levitation) {
            self.reset_fall_distance();
        }
        if let (Some(rider), true) = (t.rider, t.alive) {
            // travelRidden(controller, input)
            let ridden_input = match t.kind {
                MountKind::Horse => self.horse_ridden_input(h, t, rider),
                // Camel.getRiddenInput: refuseToMove() ? ZERO : super
                MountKind::Camel if t.camel_refuse_to_move => Vec3::ZERO,
                MountKind::Camel => self.horse_ridden_input(h, t, rider),
                // Pig / Strider.getRiddenInput: always forward
                MountKind::Pig | MountKind::Strider => Vec3::new(0.0, 0.0, 1.0),
                MountKind::HappyGhast => self.happy_ghast_ridden_input(rider),
            };
            match t.kind {
                MountKind::Horse => self.horse_tick_ridden(w, h, rider, ridden_input),
                MountKind::Camel => {
                    // AbstractHorse.tickRidden with Camel.getRiddenRotation (its own rotation
                    // while it refuses to move) and Camel.executeRidersJump (the dash)
                    // getRiddenRotation: refuseToMove() ? Vec2(getXRot(), getYRot()) : Vec2(controller xRot * 0.5, yRot);
                    // setRot(rotation.y, rotation.x); yRotO = yBodyRot = yHeadRot = getYRot()
                    let (y_rot, x_rot) = if t.camel_refuse_to_move { (self.y_rot, self.x_rot) } else { (rider.y_rot, rider.x_rot * 0.5f32) };
                    self.set_y_rot(y_rot % 360.0f32);
                    self.set_x_rot(x_rot % 360.0f32);
                    self.y_rot_o = self.y_rot;
                    if self.on_ground {
                        if h.player_jump_pending_scale > 0.0 && !self.jumping {
                            self.camel_execute_riders_jump(w, h, t, h.player_jump_pending_scale);
                        }
                        h.player_jump_pending_scale = 0.0;
                    }
                    // Camel.tickRidden: controller.zza > 0 && sitting && !inPoseTransition -> standUp()
                    if rider.zza > 0.0 && t.camel_sitting_still {
                        t.camel_stood_up = true;
                    }
                }
                MountKind::Pig | MountKind::Strider => {
                    // Pig / Strider.tickRidden: setRot(controller yRot, xRot * 0.5);
                    // yRotO = yBodyRot = yHeadRot = yRot; steering.tickBoost() (super: nothing)
                    self.set_y_rot(rider.y_rot % 360.0f32);
                    self.set_x_rot((rider.x_rot * 0.5f32) % 360.0f32);
                    self.y_rot_o = self.y_rot;
                    t.steering.tick_boost(t.boost_time_total);
                }
                MountKind::HappyGhast => {
                    // HappyGhast.tickRidden: getRiddenRotation = (controller xRot * 0.5F, yRot);
                    // yRot += wrapDegrees(rotation.y - yRot) * 0.08F; setRot(yRot, rotation.x);
                    // yRotO = yBodyRot = yHeadRot = yRot
                    let (rot_x, rot_y) = (rider.x_rot * 0.5f32, rider.y_rot);
                    let mut y_rot = self.y_rot;
                    let diff = mth::wrap_degreesf(rot_y - y_rot);
                    y_rot += diff * 0.08f32;
                    self.set_y_rot(y_rot % 360.0f32);
                    self.set_x_rot(rot_x % 360.0f32);
                    self.y_rot_o = y_rot;
                    t.body_rot = Some(y_rot);
                }
            }
            // canSimulateMovement(): setSpeed(getRiddenSpeed(controller)); travel(riddenInput)
            let movement_speed = self.attributes.value(crate::attributes::Attribute::MovementSpeed);
            self.mount.ridden_speed = match t.kind {
                // AbstractHorse.getRiddenSpeed: (float)getAttributeValue(MOVEMENT_SPEED)
                MountKind::Horse => movement_speed as f32,
                // Pig.getRiddenSpeed: (float)(MOVEMENT_SPEED * 0.225 * steering.boostFactor())
                MountKind::Pig => (movement_speed * 0.225 * t.steering.boost_factor(t.boost_time_total) as f64) as f32,
                // Strider.getRiddenSpeed: (float)(MOVEMENT_SPEED * (isSuffocating() ? 0.35F : 0.55F) * boostFactor())
                MountKind::Strider => {
                    let f = if t.strider_suffocating { 0.35f32 } else { 0.55f32 };
                    (movement_speed * f as f64 * t.steering.boost_factor(t.boost_time_total) as f64) as f32
                }
                // Camel.getRiddenSpeed: (float)MOVEMENT_SPEED + (sprinting && getJumpCooldown() == 0 ? 0.1F : 0.0F)
                MountKind::Camel => movement_speed as f32 + if rider.sprinting && h.dash_cooldown == 0 { 0.1f32 } else { 0.0 },
                // LivingEntity.getRiddenSpeed: getSpeed() (HappyGhast.travel does not read it)
                MountKind::HappyGhast => self.mount.ridden_speed,
            };
            let mut travel_input = ridden_input;
            if t.kind == MountKind::Camel && t.camel_refuse_to_move && self.on_ground {
                // Camel.travel: refuseToMove() && onGround() -> no horizontal movement
                self.set_delta_movement(self.delta_movement.multiply(0.0, 1.0, 0.0));
                travel_input = travel_input.multiply(0.0, 1.0, 0.0);
            }
            if t.kind == MountKind::HappyGhast {
                // HappyGhast.travel: speed = (float)FLYING_SPEED * 5.0F / 3.0F; travelFlying(input, speed, speed, speed)
                let speed = self.attributes.value(crate::attributes::Attribute::FlyingSpeed) as f32 * 5.0f32 / 3.0f32;
                self.travel_flying(w, travel_input, speed, speed, speed);
            } else {
                self.travel(w, travel_input);
            }
        }
        // isLocalInstanceAuthoritative()
        self.apply_effects_from_blocks(w);
        // level.isClientSide(): calculateEntityAnimation(omnidirectionalAirMover() = false)
        if t.kind == MountKind::Strider {
            let p = self.position;
            h.walk.calculate(p.x - self.xo, p.y - self.yo, p.z - self.zo, false, t.alive, t.baby);
        }
        // pushEntities(): on the client only the local player is pushed, and it rides this horse
        // ---- the rest of LivingEntity.tick() ----
        while self.y_rot - self.y_rot_o < -180.0 {
            self.y_rot_o -= 360.0;
        }
        while self.y_rot - self.y_rot_o >= 180.0 {
            self.y_rot_o += 360.0;
        }
        while self.x_rot - self.x_rot_o < -180.0 {
            self.x_rot_o -= 360.0;
        }
        while self.x_rot - self.x_rot_o >= 180.0 {
            self.x_rot_o += 360.0;
        }
        // refreshDirtyAttributes(): the integration layer refreshes the entity's dimensions
        self.attributes.clear_updates();
        // ---- AbstractHorse.tick() ----
        if matches!(t.kind, MountKind::Horse | MountKind::Camel) {
            h.tick_tail(&mut t.flags);
        }
        if t.kind == MountKind::Strider {
            // Strider.tick(): floatStrider() after super.tick()
            if self.is_in_lava() {
                // CollisionContext.of(this).isAbove(getLiquidCollisionShape(), blockPosition(), true)
                let above_shape = self.position.y > self.block_position.y as f64 + 0.5 - (1.0E-5f32 as f64);
                if above_shape && w.fluid_state(self.block_position.above()).kind != FluidKind::Lava {
                    self.on_ground = true;
                } else {
                    self.set_delta_movement(self.delta_movement.scale(0.5).add(0.0, 0.05, 0.0));
                }
            }
        }
        if t.kind == MountKind::Camel {
            // Camel.tick(): the dash ends on landing; dashCooldown counts down
            if t.camel_dashing && h.dash_cooldown < 50 && (self.on_ground || self.is_in_water() || self.is_in_lava()) {
                t.camel_dashing = false;
            }
            if h.dash_cooldown > 0 {
                h.dash_cooldown -= 1;
            }
        }
    }

    /// `HappyGhast.getRiddenInput(controller, selfInput)`
    fn happy_ghast_ridden_input(&mut self, rider: RiderInput) -> Vec3 {
        let strafe = rider.xxa;
        let mut forward = 0.0f32;
        let mut up = 0.0f32;
        if rider.zza != 0.0 {
            let mut forward_look = mth::cosf(rider.x_rot * mth::DEG_TO_RAD);
            let mut up_look = -mth::sinf(rider.x_rot * mth::DEG_TO_RAD);
            if rider.zza < 0.0 {
                forward_look *= -0.5f32;
                up_look *= -0.5f32;
            }
            up = up_look;
            forward = forward_look;
        }
        if rider.jumping {
            up += 0.5f32;
        }
        // new Vec3(strafe, up, forward).scale(3.9F * getAttributeValue(FLYING_SPEED))
        let s = 3.9f32 as f64 * self.attributes.value(crate::attributes::Attribute::FlyingSpeed);
        Vec3::new(strafe as f64 * s, up as f64 * s, forward as f64 * s)
    }

    /// `LivingEntity.travelFlying(input, waterSpeed, lavaSpeed, airSpeed)`
    fn travel_flying<W: World>(&mut self, w: &W, input: Vec3, water_speed: f32, lava_speed: f32, air_speed: f32) {
        let (speed, drag) = if self.is_in_water() {
            (water_speed, 0.8f32 as f64)
        } else if self.is_in_lava() {
            (lava_speed, 0.5)
        } else {
            (air_speed, 0.91f32 as f64)
        };
        self.move_relative(speed, input);
        let delta = self.get_delta_movement();
        self.entity_move(w, MoverType::SelfMove, delta);
        self.set_delta_movement(self.get_delta_movement().scale(drag));
    }

    /// `AbstractHorse.getRiddenInput(controller, selfInput)`
    fn horse_ridden_input(&self, h: &HorseState, t: &HorseTick, rider: RiderInput) -> Vec3 {
        if self.on_ground && h.player_jump_pending_scale == 0.0 && t.flags & HORSE_FLAG_STANDING != 0 && !h.allow_stand_sliding {
            return Vec3::ZERO;
        }
        let sideways = rider.xxa * 0.5f32;
        let mut forward = rider.zza;
        if forward <= 0.0 {
            forward *= 0.25f32;
        }
        Vec3::new(sideways as f64, 0.0, forward as f64)
    }

    /// `AbstractHorse.tickRidden(controller, riddenInput)`
    fn horse_tick_ridden<W: World>(&mut self, w: &W, h: &mut HorseState, rider: RiderInput, ridden_input: Vec3) {
        // getRiddenRotation(controller) = (controller.getXRot() * 0.5F, controller.getYRot());
        // setRot(rotation.y, rotation.x)
        self.set_y_rot(rider.y_rot % 360.0f32);
        self.set_x_rot((rider.x_rot * 0.5f32) % 360.0f32);
        // yRotO = yBodyRot = yHeadRot = getYRot()
        self.y_rot_o = self.y_rot;
        // isLocalInstanceAuthoritative()
        if self.on_ground {
            if h.player_jump_pending_scale > 0.0 && !self.jumping {
                self.execute_riders_jump(w, h.player_jump_pending_scale, ridden_input);
            }
            h.player_jump_pending_scale = 0.0;
        }
    }

    /// `AbstractHorse.executeRidersJump(amount, input)`
    fn execute_riders_jump<W: World>(&mut self, w: &W, amount: f32, input: Vec3) {
        let impulse = self.get_jump_power_scaled(w, amount) as f64;
        let movement = self.delta_movement;
        self.set_delta_movement3(movement.x, impulse, movement.z);
        if input.z > 0.0 {
            let sin = mth::sinf(self.y_rot * mth::DEG_TO_RAD);
            let cos = mth::cosf(self.y_rot * mth::DEG_TO_RAD);
            self.set_delta_movement(self.delta_movement.add((-0.4f32 * sin * amount) as f64, 0.0, (0.4f32 * cos * amount) as f64));
        }
    }

    /// The head of `Strider.tick()`, before `super.tick()`: `setSuffocating(!inWarmBlocks &&
    /// !onWarmStrider)` unless it has no AI (the speed modifier is applied here, the data flag by
    /// the caller from `t.strider_suffocating`).
    pub fn strider_pre_tick<W: World>(&mut self, w: &W, no_ai: bool) -> Option<bool> {
        if no_ai {
            return None;
        }
        // stateInside / stateOn in BlockTags.STRIDER_WARM_BLOCKS (lava) || getFluidHeight(LAVA) > 0
        let inside = w.props(w.block_state(self.block_position)).fluid.kind == FluidKind::Lava;
        let on_pos = self.get_on_pos_legacy(w);
        let on = w.props(w.block_state(on_pos)).fluid.kind == FluidKind::Lava;
        let warm = inside || on || self.get_fluid_height(FluidKind::Lava) > 0.0;
        // onWarmStrider: a strider riding a strider (not simulated here)
        let suffocating = !warm;
        let m = crate::attributes::Modifier {
            id: crate::attributes::ModifierId::minecraft("suffocating"),
            amount: -0.34f32 as f64,
            operation: crate::attributes::Operation::AddMultipliedBase,
        };
        let inst = self.attributes.instance_mut(crate::attributes::Attribute::MovementSpeed);
        if suffocating {
            // addOrUpdateTransientModifier
            inst.remove_modifier(m.id);
            inst.add_transient_modifier(m);
        } else {
            inst.remove_modifier(m.id);
        }
        Some(suffocating)
    }

    /// `Camel.executeRidersJump(amount, input)`: the dash.
    fn camel_execute_riders_jump<W: World>(&mut self, w: &W, h: &mut HorseState, t: &mut HorseTick, amount: f32) {
        let jump_momentum = self.get_jump_power_scaled(w, 1.0) as f64;
        let speed = self.attributes.value(crate::attributes::Attribute::MovementSpeed);
        let block_speed_factor = self.get_block_speed_factor(w);
        let look = self.get_look_angle().multiply(1.0, 0.0, 1.0).normalize();
        // .scale(22.2222F * amount * MOVEMENT_SPEED * getBlockSpeedFactor()).add(0, 1.4285F * amount * jumpMomentum, 0)
        let push = look.scale((22.2222f32 * amount) as f64 * speed * block_speed_factor as f64).add(0.0, (1.4285f32 * amount) as f64 * jump_momentum, 0.0);
        self.add_delta_movement(push);
        h.dash_cooldown = 55;
        t.camel_dashing = true;
    }

    /// What this player, as the controlling passenger, contributes to its mount's tick.
    pub fn rider_input(&self) -> RiderInput {
        RiderInput { xxa: self.xxa, zza: self.zza, y_rot: self.y_rot, x_rot: self.x_rot, sprinting: self.is_sprinting(), jumping: self.jumping }
    }

    /// `Entity.absSnapRotationTo(yRot, xRot)` (e.g. `AbstractHorse.addPassenger`).
    pub fn abs_snap_rotation_to(&mut self, y_rot: f32, x_rot: f32) {
        self.set_y_rot(y_rot % 360.0f32);
        self.set_x_rot(mth::clampf(x_rot, -90.0, 90.0) % 360.0f32);
        self.y_rot_o = self.y_rot;
        self.x_rot_o = self.x_rot;
    }
}
