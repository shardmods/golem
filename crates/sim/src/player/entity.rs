//! Port of `net.minecraft.world.entity.Entity` (the parts a local player exercises).

use golem_math::direction::Axis;
use golem_math::shapes::{self};
use golem_math::{java, mth, BlockPos, Vec3, Ver, AABB};

use super::{LocalPlayer, Movement, MoverType, Pose};
use crate::clip;
use crate::collision::{self, CollisionCtx, Source};
use crate::world::{flags, BlockKind, BlockProps, FluidKind, StateId, World};

impl LocalPlayer {
    // ------------------------------------------------------------------
    // position / rotation
    // ------------------------------------------------------------------

    /// `Entity.setPos(x, y, z)`
    pub fn set_pos(&mut self, x: f64, y: f64, z: f64) {
        self.set_pos_raw(x, y, z);
        self.bb = self.make_bounding_box();
    }

    /// `Entity.setPos(Vec3)`
    #[inline]
    pub fn set_pos_vec(&mut self, p: Vec3) {
        self.set_pos(p.x, p.y, p.z);
    }

    /// `Entity.makeBoundingBox()`
    #[inline]
    pub(crate) fn make_bounding_box(&self) -> AABB {
        self.dimensions.make_bounding_box(self.position.x, self.position.y, self.position.z)
    }

    /// `Entity.makeBoundingBox(Vec3)`
    #[inline]
    pub(crate) fn make_bounding_box_at(&self, p: Vec3) -> AABB {
        self.dimensions.make_bounding_box(p.x, p.y, p.z)
    }

    /// `Entity.setPosRaw(x, y, z)`
    pub(crate) fn set_pos_raw(&mut self, x: f64, y: f64, z: f64) {
        if self.position.x != x || self.position.y != y || self.position.z != z {
            self.position = Vec3::new(x, y, z);
            let fx = mth::floor(x);
            let fy = mth::floor(y);
            let fz = mth::floor(z);
            if fx != self.block_position.x || fy != self.block_position.y || fz != self.block_position.z {
                self.block_position = BlockPos::new(fx, fy, fz);
                self.in_block_state = None;
            }
        }
    }

    /// `Entity.refreshDimensions()` of a vehicle body whose size the integration layer computed
    /// (a camel sitting down, a baby growing up): `dimensions = d; eyeHeight = d.eyeHeight;
    /// reapplyPosition()` (the client never fudges the position).
    pub fn set_body_dimensions(&mut self, d: super::Dimensions) {
        self.dimensions = d;
        self.eye_height = d.eye_height;
        self.reapply_position();
    }

    /// `Entity.reapplyPosition()`
    pub(crate) fn reapply_position(&mut self) {
        self.last_known_position = None;
        self.set_pos(self.position.x, self.position.y, self.position.z);
    }

    /// `Entity.setOldPosAndRot()`
    pub fn set_old_pos_and_rot(&mut self) {
        self.xo = self.position.x;
        self.yo = self.position.y;
        self.zo = self.position.z;
        self.y_rot_o = self.y_rot;
        self.x_rot_o = self.x_rot;
    }

    /// `Entity.oldPosition()`
    #[inline]
    pub(crate) fn old_position(&self) -> Vec3 {
        Vec3::new(self.xo, self.yo, self.zo)
    }

    /// `Entity.turn(xo, yo)`: apply a mouse movement (already scaled by
    /// [`crate::input::mouse_turn_deltas`]).
    pub fn turn(&mut self, xo: f64, yo: f64) {
        let x_delta = yo as f32 * 0.15f32;
        let y_delta = xo as f32 * 0.15f32;
        self.set_x_rot(self.x_rot + x_delta);
        self.set_y_rot(self.y_rot + y_delta);
        self.set_x_rot(mth::clampf(self.x_rot, -90.0, 90.0));
        self.x_rot_o += x_delta;
        self.y_rot_o += y_delta;
        self.x_rot_o = mth::clampf(self.x_rot_o, -90.0, 90.0);
        // vehicle.onPassengerTurned(this)
        self.on_passenger_turned();
    }

    /// `AbstractBoat.onPassengerTurned(passenger)` → `clampRotation(passenger)` with the local
    /// player as the passenger (other vehicles do nothing here).
    pub fn on_passenger_turned(&mut self) {
        let Some(boat_y_rot) = self.vehicle.and_then(|v| v.boat_y_rot) else { return };
        if self.ver >= Ver::V26_3 {
            // 26.3: float yDelta = clampRotation(passenger); passenger.yRotO += yDelta
            let y_delta = self.boat_clamp_rotation_26_3(boat_y_rot);
            self.y_rot_o += y_delta;
            return;
        }
        // passenger.setYBodyRot(boat.getYRot()): render state
        let diff = mth::wrap_degreesf(self.y_rot - boat_y_rot);
        let target_diff = mth::clampf(diff, -105.0, 105.0);
        self.y_rot_o += target_diff - diff;
        self.set_y_rot(self.y_rot + target_diff - diff);
        // passenger.setYHeadRot(passenger.getYRot())
        self.y_head_rot = self.y_rot;
    }

    /// 26.3 `AbstractBoat.clampRotation(passenger)` for a passenger that is not a `Mob` (the
    /// body rotation it sets is render state); returns the yaw change.
    fn boat_clamp_rotation_26_3(&mut self, boat_y_rot: f32) -> f32 {
        let delta = mth::wrap_degreesf(self.y_rot - boat_y_rot);
        let target_delta = mth::clampf(delta, -105.0, 105.0);
        self.set_y_rot(self.y_rot + target_delta - delta);
        target_delta - delta
    }

    /// The rotation half of `AbstractBoat.positionRider(passenger)` with the local player as
    /// the passenger: `setYRot(getYRot() + deltaRotation)`, then `clampRotation` (head and body
    /// rotations are render state).
    pub fn boat_turn_rider(&mut self, delta_rotation: f32) {
        self.set_y_rot(self.y_rot + delta_rotation);
        self.y_head_rot += delta_rotation;
        if self.ver >= Ver::V26_3 {
            // 26.3: the local player is local-authoritative, so it turns; clampRotation's result
            // is not added to yRotO here
            if let Some(boat_y_rot) = self.vehicle.and_then(|v| v.boat_y_rot) {
                self.boat_clamp_rotation_26_3(boat_y_rot);
            }
            return;
        }
        self.on_passenger_turned();
    }

    /// `Entity.setDeltaMovement(Vec3)`
    #[inline(always)]
    pub fn set_delta_movement(&mut self, v: Vec3) {
        if v.is_finite() {
            self.delta_movement = v;
        }
    }

    /// `Entity.setDeltaMovement(x, y, z)`
    #[inline(always)]
    pub fn set_delta_movement3(&mut self, x: f64, y: f64, z: f64) {
        self.set_delta_movement(Vec3::new(x, y, z));
    }

    /// `Entity.addDeltaMovement(Vec3)`
    #[inline(always)]
    pub fn add_delta_movement(&mut self, momentum: Vec3) {
        if momentum.is_finite() {
            self.set_delta_movement(self.delta_movement.add_vec(momentum));
        }
    }

    /// `Entity.push(xa, ya, za)`
    pub fn push(&mut self, xa: f64, ya: f64, za: f64) {
        if xa.is_finite() && ya.is_finite() && za.is_finite() {
            self.set_delta_movement(self.delta_movement.add(xa, ya, za));
        }
    }

    /// `Entity.getEyeY()`
    #[inline(always)]
    pub fn get_eye_y(&self) -> f64 {
        self.position.y + self.eye_height as f64
    }

    /// `Entity.getEyeHeight()`
    #[inline(always)]
    pub fn get_eye_height(&self) -> f32 {
        self.eye_height
    }

    /// `Entity.getEyePosition()`
    #[inline]
    pub fn get_eye_position(&self) -> Vec3 {
        Vec3::new(self.position.x, self.get_eye_y(), self.position.z)
    }

    /// `Entity.getBbWidth()`
    #[inline(always)]
    pub fn get_bb_width(&self) -> f32 {
        self.dimensions.width
    }

    /// `Entity.getBbHeight()`
    #[inline(always)]
    pub fn get_bb_height(&self) -> f32 {
        self.dimensions.height
    }

    /// `Entity.calculateViewVector(xRot, yRot)`
    #[inline]
    pub fn calculate_view_vector(x_rot: f32, y_rot: f32) -> Vec3 {
        let real_x_rot = x_rot * mth::DEG_TO_RAD;
        let real_y_rot = -y_rot * mth::DEG_TO_RAD;
        let y_cos = mth::cosf(real_y_rot);
        let y_sin = mth::sinf(real_y_rot);
        let x_cos = mth::cosf(real_x_rot);
        let x_sin = mth::sinf(real_x_rot);
        Vec3::new((y_sin * x_cos) as f64, (-x_sin) as f64, (y_cos * x_cos) as f64)
    }

    /// `Entity.getLookAngle()`
    #[inline]
    pub fn get_look_angle(&self) -> Vec3 {
        Self::calculate_view_vector(self.x_rot, self.y_rot)
    }

    /// `LocalPlayer.getViewYRot(1.0F)`: up to 26.2 `yHeadRot` while riding, `getYRot()`
    /// otherwise; 26.3 always `getYRot(1.0F)`.
    #[inline]
    pub fn get_view_y_rot(&self) -> f32 {
        if self.is_passenger() && self.ver < Ver::V26_3 { self.y_head_rot } else { self.y_rot }
    }

    /// `Entity.getViewVector(1.0F)` with `LocalPlayer.getViewXRot` / `getViewYRot` (what
    /// `Entity.pick` casts along).
    #[inline]
    pub fn get_view_vector(&self) -> Vec3 {
        Self::calculate_view_vector(self.x_rot, self.get_view_y_rot())
    }

    /// `Entity.getForward()`: `Vec3.directionFromRotation(getRotationVector())`
    #[inline]
    pub fn get_forward(&self) -> Vec3 {
        Vec3::direction_from_rotation(self.x_rot, self.y_rot)
    }

    // ------------------------------------------------------------------
    // shared flags
    // ------------------------------------------------------------------

    #[inline(always)]
    pub(crate) fn get_shared_flag(&self, flag: u8) -> bool {
        self.shared_flags & (1 << flag) != 0
    }

    #[inline(always)]
    pub(crate) fn set_shared_flag(&mut self, flag: u8, value: bool) {
        if value {
            self.shared_flags |= 1 << flag;
        } else {
            self.shared_flags &= !(1 << flag);
        }
    }

    /// `Entity.isSprinting()`
    #[inline(always)]
    pub fn is_sprinting(&self) -> bool {
        self.get_shared_flag(3)
    }

    /// `LivingEntity.isFallFlying()`
    #[inline(always)]
    pub fn is_fall_flying(&self) -> bool {
        self.get_shared_flag(7)
    }

    /// `Entity.isRemoved()`
    #[inline(always)]
    pub fn is_removed(&self) -> bool {
        self.removed
    }

    /// `Entity.isAlive()` (`LivingEntity`: `!isRemoved() && getHealth() > 0`)
    #[inline(always)]
    pub fn is_alive(&self) -> bool {
        !self.removed && self.health > 0.0
    }

    /// `Entity.isPassenger()`
    #[inline(always)]
    pub fn is_passenger(&self) -> bool {
        self.vehicle.is_some()
    }

    /// `Entity.isInWater()`
    #[inline(always)]
    pub fn is_in_water(&self) -> bool {
        self.was_touching_water
    }

    /// `Entity.isInLava()`
    #[inline(always)]
    pub fn is_in_lava(&self) -> bool {
        !self.first_tick && self.fluid_interaction.lava.height > 0.0
    }

    /// `Entity.isInLiquid()`
    #[inline(always)]
    pub fn is_in_liquid(&self) -> bool {
        self.is_in_water() || self.is_in_lava()
    }

    /// `Entity.isInShallowWater()` with `LocalPlayer.isUnderWater()` (`wasUnderwater`)
    #[inline(always)]
    pub fn is_in_shallow_water(&self) -> bool {
        self.is_in_water() && !self.is_under_water()
    }

    /// `Entity.isEyeInFluid(FluidTags.WATER)`
    #[inline(always)]
    pub fn is_eye_in_water(&self) -> bool {
        self.fluid_interaction.water.eyes_inside
    }

    /// `Entity.getFluidHeight(tag)`
    #[inline(always)]
    pub fn get_fluid_height(&self, kind: FluidKind) -> f64 {
        match kind {
            FluidKind::Water => self.fluid_interaction.water.height,
            FluidKind::Lava => self.fluid_interaction.lava.height,
            FluidKind::Empty => 0.0,
        }
    }

    /// `Entity.getFluidJumpThreshold()`
    #[inline(always)]
    pub fn get_fluid_jump_threshold(&self) -> f64 {
        if (self.eye_height as f64) < 0.4 {
            0.0
        } else {
            0.4
        }
    }

    /// `LivingEntity.isVisuallySwimming()`:
    /// `hasPose(SWIMMING) || !isFallFlying() && hasPose(FALL_FLYING)`
    #[inline(always)]
    pub fn is_visually_swimming(&self) -> bool {
        self.pose == Pose::Swimming || !self.is_fall_flying() && self.pose == Pose::FallFlying
    }

    /// `Entity.isVisuallyCrawling()`
    #[inline(always)]
    pub fn is_visually_crawling(&self) -> bool {
        self.is_visually_swimming() && !self.is_in_water()
    }

    /// `Entity.resetFallDistance()`
    #[inline(always)]
    pub fn reset_fall_distance(&mut self) {
        self.fall_distance = 0.0;
    }

    /// `Entity.checkFallDistanceAccumulation()`
    pub(crate) fn check_fall_distance_accumulation(&mut self) {
        if self.delta_movement.y > -0.5 && self.fall_distance > 1.0 {
            self.fall_distance = 1.0;
        }
    }

    /// `Entity.getInBlockState()`
    #[inline]
    pub(crate) fn get_in_block_state<W: World>(&mut self, w: &W) -> StateId {
        match self.in_block_state {
            Some(s) => s,
            None => {
                let s = w.block_state(self.block_position);
                self.in_block_state = Some(s);
                s
            }
        }
    }

    // ------------------------------------------------------------------
    // collision context
    // ------------------------------------------------------------------

    /// `this instanceof LivingEntity`
    #[inline(always)]
    pub(crate) fn is_living_body(&self) -> bool {
        matches!(self.body, super::Body::Player | super::Body::Mount)
    }

    /// `isLocalInstanceAuthoritative()` on the client: the local player and what it controls,
    /// not a falling block.
    #[inline(always)]
    pub(crate) fn is_local_instance_authoritative(&self) -> bool {
        self.body != super::Body::Remote
    }

    /// `canSimulateMovement()`: up to 26.2 `isLocalInstanceAuthoritative()`; 26.3 also
    /// `MoveSimulationType.SERVER_AND_CLIENT` (falling blocks, items, projectiles, ...).
    #[inline(always)]
    pub(crate) fn can_simulate_movement(&self) -> bool {
        self.is_local_instance_authoritative() || (self.ver >= Ver::V26_3 && self.body == super::Body::Remote && self.remote.server_and_client)
    }

    /// `CollisionContext.of(this)`
    #[inline]
    pub(crate) fn collision_ctx(&self) -> CollisionCtx {
        CollisionCtx {
            descending: self.is_shift_key_down(),
            entity_bottom: self.position.y,
            fall_distance: self.fall_distance,
            can_walk_on_powder_snow: self.leather_boots,
            falling_block: self.body == super::Body::Remote && self.remote.falling_block,
        }
    }

    #[inline]
    pub(crate) fn source(&self) -> Source {
        Source { ctx: self.collision_ctx(), x: self.position.x, z: self.position.z }
    }

    /// `level.noCollision(this, box)`
    pub(crate) fn no_collision<W: World>(&mut self, w: &W, bx: &AABB) -> bool {
        let source = self.source();
        collision::no_collision(w, &source, bx, &mut self.entity_boxes2)
    }

    // ------------------------------------------------------------------
    // tick
    // ------------------------------------------------------------------

    /// `Entity.baseTick()`
    pub(crate) fn entity_base_tick<W: World>(&mut self, w: &W) {
        self.compute_speed();
        self.in_block_state = None;
        // boardingCooldown, handlePortal, sprint particles: no simulation state
        self.was_in_powder_snow = self.is_in_powder_snow;
        self.is_in_powder_snow = false;
        self.was_eye_in_water = self.is_eye_in_water();
        self.update_fluid_interaction(w);
        self.update_swimming(w);
        // clearFire()
        if self.is_in_lava() {
            self.fall_distance *= 0.5;
        }
        // checkBelowWorld(): onBelowWorld only hurts (server side)
        self.first_tick = false;
    }

    /// `Entity.computeSpeed()`
    fn compute_speed(&mut self) {
        let last = *self.last_known_position.get_or_insert(self.position);
        self.last_known_speed = self.position.subtract(last);
        self.last_known_position = Some(self.position);
    }

    /// `Entity.updateSwimming()`
    pub(crate) fn entity_update_swimming<W: World>(&mut self, w: &W) {
        if self.is_swimming() {
            let v = self.is_sprinting() && self.is_in_water() && !self.is_passenger();
            self.set_shared_flag(4, v);
        } else {
            let v = self.is_sprinting()
                && self.is_under_water()
                && !self.is_passenger()
                && w.fluid_state(self.block_position).kind == FluidKind::Water;
            self.set_shared_flag(4, v);
        }
    }

    /// `Entity.updateFluidInteraction()`
    pub(crate) fn update_fluid_interaction<W: World>(&mut self, w: &W) -> bool {
        let pushed = self.is_pushed_by_fluid();
        // getFluidInteractionBox(): getBoundingBox().deflate(0.001), then
        // vehicle.modifyPassengerFluidInteractionBox(box) (AbstractBoat; others return it as is)
        let mut fluid_box = Some(self.bb.deflate1(0.001));
        if let Some(boat_max_y) = self.vehicle.and_then(|v| v.boat_fluid_clip) {
            fluid_box = fluid_box.and_then(|b| {
                if boat_max_y >= b.max_y {
                    None
                } else {
                    Some(AABB::new(b.min_x, java::max(b.min_y, boat_max_y), b.min_z, b.max_x, b.max_y, b.max_z))
                }
            });
        }
        self.fluid_interaction.update(
            w,
            self.ver,
            fluid_box.as_ref(),
            self.bb.min_y,
            self.block_position.x,
            self.get_eye_y(),
            self.block_position.z,
            !pushed,
        );
        let in_water = self.fluid_interaction.water.height > 0.0;
        let in_lava = self.fluid_interaction.lava.height > 0.0;
        if in_water {
            self.reset_fall_distance();
            // doWaterSplashEffect(): sounds and particles only
        }
        self.was_touching_water = in_water;
        if pushed {
            if in_water {
                if let Some(impulse) = self.fluid_interaction.water.current_impulse(self.delta_movement, 0.014, self.body == super::Body::Player) {
                    self.add_delta_movement(impulse);
                }
            }
            if in_lava {
                let lava_flow_scale = if w.fast_lava() { 0.007 } else { 0.0023333333333333335 };
                if let Some(impulse) =
                    self.fluid_interaction.lava.current_impulse(self.delta_movement, lava_flow_scale, self.body == super::Body::Player)
                {
                    self.add_delta_movement(impulse);
                }
            }
        }
        in_water || in_lava
    }

    // ------------------------------------------------------------------
    // ground / supporting block
    // ------------------------------------------------------------------

    /// `Entity.setOnGround(boolean)`
    pub fn set_on_ground<W: World>(&mut self, w: &W, on_ground: bool) {
        self.on_ground = on_ground;
        self.check_supporting_block(w, on_ground, None);
    }

    /// `Entity.setOnGroundWithMovement(onGround, horizontalCollision, movement)`
    pub(crate) fn set_on_ground_with_movement<W: World>(
        &mut self,
        w: &W,
        on_ground: bool,
        horizontal_collision: bool,
        movement: Vec3,
    ) {
        self.on_ground = on_ground;
        self.horizontal_collision = horizontal_collision;
        self.check_supporting_block(w, on_ground, Some(movement));
    }

    /// `Entity.checkSupportingBlock(onGround, movement)`
    pub(crate) fn check_supporting_block<W: World>(&mut self, w: &W, on_ground: bool, movement: Option<Vec3>) {
        if on_ground {
            let bb = self.bb;
            let test_area = AABB::new(bb.min_x, bb.min_y - 1.0E-6, bb.min_z, bb.max_x, bb.min_y, bb.max_z);
            let ctx = self.collision_ctx();
            let mut supporting_block = collision::find_supporting_block(w, &ctx, self.position, &test_area);
            if supporting_block.is_some() || self.on_ground_no_blocks {
                self.main_supporting_block_pos = supporting_block;
            } else if let Some(movement) = movement {
                let on_ground_collision_test_area = test_area.move_by(-movement.x, 0.0, -movement.z);
                supporting_block = collision::find_supporting_block(w, &ctx, self.position, &on_ground_collision_test_area);
                self.main_supporting_block_pos = supporting_block;
            }
            self.on_ground_no_blocks = supporting_block.is_none();
        } else {
            self.on_ground_no_blocks = false;
            if self.main_supporting_block_pos.is_some() {
                self.main_supporting_block_pos = None;
            }
        }
    }

    /// `Entity.getOnPos(float offset)`
    pub(crate) fn get_on_pos<W: World>(&self, w: &W, offset: f32) -> BlockPos {
        if let Some(on_pos) = self.main_supporting_block_pos {
            if !(offset > 1.0E-5f32) {
                return on_pos;
            }
            let below = w.props(w.block_state(on_pos));
            if (!(offset as f64 <= 0.5) || !below.has(flags::FENCES)) && !below.has(flags::WALLS) && !below.has(flags::FENCE_GATE) {
                on_pos.at_y(mth::floor(self.position.y - offset as f64))
            } else {
                on_pos
            }
        } else {
            BlockPos::new(
                mth::floor(self.position.x),
                mth::floor(self.position.y - offset as f64),
                mth::floor(self.position.z),
            )
        }
    }

    /// `Entity.getOnPosLegacy()`
    #[inline]
    pub(crate) fn get_on_pos_legacy<W: World>(&self, w: &W) -> BlockPos {
        self.get_on_pos(w, 0.2)
    }

    /// `Entity.getBlockPosBelowThatAffectsMyMovement()`
    #[inline]
    pub(crate) fn get_block_pos_below_that_affects_my_movement<W: World>(&self, w: &W) -> BlockPos {
        self.get_on_pos(w, 0.500001)
    }

    /// `Entity.getBlockJumpFactor()`
    pub(crate) fn get_block_jump_factor<W: World>(&self, w: &W) -> f32 {
        let here = w.props(w.block_state(self.block_position)).jump_factor;
        let below = w.props(w.block_state(self.get_block_pos_below_that_affects_my_movement(w))).jump_factor;
        if here as f64 == 1.0 {
            below
        } else {
            here
        }
    }

    /// `Entity.getBlockSpeedFactor()`
    pub(crate) fn entity_get_block_speed_factor<W: World>(&self, w: &W) -> f32 {
        let state = w.props(w.block_state(self.block_position));
        let here = state.speed_factor;
        if state.kind != BlockKind::WaterBlock && !state.has(flags::BUBBLE_COLUMN) {
            if here as f64 == 1.0 {
                w.props(w.block_state(self.get_block_pos_below_that_affects_my_movement(w))).speed_factor
            } else {
                here
            }
        } else {
            here
        }
    }

    // ------------------------------------------------------------------
    // move
    // ------------------------------------------------------------------

    /// `Entity.move(moverType, delta)`
    pub(crate) fn entity_move<W: World>(&mut self, w: &W, mover_type: MoverType, mut delta: Vec3) {
        if self.no_physics {
            self.set_pos(self.position.x + delta.x, self.position.y + delta.y, self.position.z + delta.z);
            self.horizontal_collision = false;
            self.vertical_collision = false;
            self.vertical_collision_below = false;
            self.minor_horizontal_collision = false;
            return;
        }
        // MoverType.PISTON (limitPistonMovement) is server driven and not simulated.
        if self.stuck_speed_multiplier.length_sqr() > 1.0E-7 {
            if mover_type != MoverType::Piston {
                delta = delta.multiply_vec(self.stuck_speed_multiplier);
            }
            self.stuck_speed_multiplier = Vec3::ZERO;
            self.set_delta_movement(Vec3::ZERO);
        }
        delta = self.maybe_back_off_from_edge(w, delta, mover_type);
        let movement = self.collide(w, delta);
        let movement_length = movement.length_sqr();
        if movement_length > 1.0E-7 || delta.length_sqr() - movement_length < 1.0E-7 {
            if self.fall_distance != 0.0 && movement_length >= 1.0 {
                let check_distance = java::min(movement.length(), 8.0);
                let check_to = self.position.add_vec(movement.normalize().scale(check_distance));
                if self.clip_fall_damage_resetting(w, self.position, check_to) {
                    self.reset_fall_distance();
                }
            }
            let pos = self.position;
            let new_position = pos.add_vec(movement);
            self.add_movement_this_tick(Movement { from: pos, to: new_position, axis_dependent_original_movement: Some(delta) });
            self.set_pos_vec(new_position);
        }
        let x_collision = !mth::equal(delta.x, movement.x);
        let z_collision = !mth::equal(delta.z, movement.z);
        self.horizontal_collision = x_collision || z_collision;
        let moved_vertically = delta.y.abs() > 0.0;
        if moved_vertically || self.is_local_instance_authoritative() {
            self.vertical_collision = delta.y != movement.y;
            self.vertical_collision_below = self.vertical_collision && delta.y < 0.0;
            self.set_on_ground_with_movement(w, self.vertical_collision_below, self.horizontal_collision, movement);
        }
        if self.horizontal_collision {
            self.minor_horizontal_collision = self.is_horizontal_collision_minor(movement);
        } else {
            self.minor_horizontal_collision = false;
        }
        let effect_pos = self.get_on_pos_legacy(w);
        let effect_state = *w.props(w.block_state(effect_pos));
        if self.is_local_instance_authoritative() {
            self.check_fall_damage(w, movement.y, self.on_ground);
        }
        if self.removed {
            return;
        }
        if self.ver == Ver::V26_1 {
            // 26.1.x: no restitution model.
            if self.horizontal_collision {
                let v = self.delta_movement;
                self.set_delta_movement3(if x_collision { 0.0 } else { v.x }, v.y, if z_collision { 0.0 } else { v.z });
            }
            if self.can_simulate_movement() && delta.y != movement.y {
                // onBlock.updateEntityMovementAfterFallOn(level, this)
                let bounce_factor: Option<f64> = match effect_state.kind {
                    BlockKind::Slime => Some(1.0),
                    // BedBlock.bounceUp: -movement.y * 0.66F * factor
                    BlockKind::Bed => Some(0.66f32 as f64),
                    _ => None,
                };
                match bounce_factor {
                    Some(f) if !self.is_suppressing_bounce() => {
                        let m = self.delta_movement;
                        if m.y < 0.0 {
                            // slime: -movement.y * factor; bed: -movement.y * 0.66F * factor
                            // (factor = entity instanceof LivingEntity ? 1.0 : 0.8)
                            let factor = if self.is_living_body() { 1.0 } else { 0.8 };
                            let y = if effect_state.kind == BlockKind::Slime { -m.y * factor } else { -m.y * f * factor };
                            self.set_delta_movement3(m.x, y, m.z);
                        }
                    }
                    _ => {
                        // Block.updateEntityMovementAfterFallOn
                        self.set_delta_movement(self.delta_movement.multiply(1.0, 0.0, 1.0));
                    }
                }
            }
        } else if self.can_simulate_movement() && (moved_vertically && self.vertical_collision || self.horizontal_collision) {
            self.restitute_movement_after_collisions(&effect_state, x_collision, z_collision, movement);
        }
        // applyMovementEmissionAndPlaySound: step sounds / game events only
        let block_speed_factor = self.get_block_speed_factor(w);
        self.set_delta_movement(self.delta_movement.multiply(block_speed_factor as f64, 1.0, block_speed_factor as f64));
    }

    /// The `level().clip(new ClipContext(from, to, FALLDAMAGE_RESETTING, WATER, this))` in
    /// `Entity.move`: whether anything is hit.
    fn clip_fall_damage_resetting<W: World>(&self, w: &W, from: Vec3, to: Vec3) -> bool {
        let block = &collision::static_shapes().block;
        clip::traverse_blocks(from, to, |pos| {
            let state = w.block_state(pos);
            let props = w.props(state);
            // ClipContext.Block.FALLDAMAGE_RESETTING shape getter (entity is a player)
            let block_hit = if props.has(flags::FALL_DAMAGE_RESETTING) || props.kind == BlockKind::EndPortalOrGateway {
                block.clip(from, to, pos).is_some()
            } else {
                false
            };
            // ClipContext.Fluid.WATER: fluidState.getShape(level, pos)
            let fluid = props.fluid;
            let liquid_hit = if fluid.kind == FluidKind::Water {
                let above_same = w.fluid_state(pos.above()).kind == fluid.kind;
                if fluid.amount == 9 && above_same {
                    block.clip(from, to, pos).is_some()
                } else {
                    // Shapes.box(0, 0, 0, 1, fluidState.getHeight(level, pos), 1)
                    let h = if above_same { 1.0f32 } else { fluid.own_height() };
                    golem_math::shapes::VoxelShape::box_shape(0.0, 0.0, 0.0, 1.0, h as f64, 1.0).clip(from, to, pos).is_some()
                }
            } else {
                false
            };
            if block_hit || liquid_hit {
                Some(())
            } else {
                None
            }
        })
        .is_some()
    }

    /// `Entity.restituteMovementAfterCollisions`
    fn restitute_movement_after_collisions(
        &mut self,
        effect_state: &BlockProps,
        x_collision: bool,
        z_collision: bool,
        movement: Vec3,
    ) {
        let living = self.is_living_body();
        let mut restitution = if self.is_suppressing_bounce() { 0.0 } else { self.get_entity_bounciness() };
        let current_movement = self.delta_movement;
        let mut movement_after_bounce = current_movement;
        if x_collision {
            movement_after_bounce = movement_after_bounce.with(Axis::X, -current_movement.x * restitution);
        }
        if z_collision {
            movement_after_bounce = movement_after_bounce.with(Axis::Z, -current_movement.z * restitution);
        }
        if self.vertical_collision {
            if self.vertical_collision_below {
                // 26.2: `-currentMovement.y < gravity`; 26.3: `<=`
                let gravity = self.get_effective_gravity();
                let slow = if self.ver >= Ver::V26_3 { -current_movement.y <= gravity } else { -current_movement.y < gravity };
                restitution = if !slow
                    && !self.is_suppressing_bounce()
                    && !effect_state.has(flags::SUPPRESSES_BOUNCE)
                {
                    // getBlockBounciness(block): float widened to double; `*= 0.8F` unless LivingEntity
                    let block_bounciness = if living { effect_state.bounce_restitution } else { effect_state.bounce_restitution * 0.8f32 };
                    java::max(restitution, block_bounciness as f64)
                } else {
                    0.0
                };
            }
            let gravity_compensation;
            let effective_drag;
            if restitution > 0.0 {
                let portion_with_movement = movement.y / current_movement.y;
                gravity_compensation = portion_with_movement * self.get_effective_gravity();
                effective_drag = mth::lerp(portion_with_movement, 1.0, self.get_air_drag() as f64);
            } else {
                gravity_compensation = 0.0;
                effective_drag = 1.0;
            }
            movement_after_bounce =
                movement_after_bounce.with(Axis::Y, (gravity_compensation - current_movement.y) * effective_drag * restitution);
        }
        self.set_delta_movement(movement_after_bounce);
    }

    /// `Entity.addMovementThisTick`
    fn add_movement_this_tick(&mut self, movement: Movement) {
        if self.movement_this_tick.len() >= 100 {
            let first = self.movement_this_tick.remove(0);
            let second = self.movement_this_tick.remove(0);
            self.movement_this_tick
                .insert(0, Movement { from: first.from, to: second.to, axis_dependent_original_movement: None });
        }
        self.movement_this_tick.push(movement);
    }

    /// `Entity.collide(movement)`
    pub(crate) fn collide<W: World>(&mut self, w: &W, movement: Vec3) -> Vec3 {
        let aabb = self.bb;
        let source = self.source();
        let mut entity_colliders = std::mem::take(&mut self.entity_boxes);
        // 26.3 widens the entity collider query by the step height.
        let entity_area = if self.ver >= Ver::V26_3 {
            aabb.expand_towards_vec(movement).expand_towards(0.0, self.max_up_step() as f64, 0.0)
        } else {
            aabb.expand_towards_vec(movement)
        };
        collision::entity_collisions(w, &entity_area, &mut entity_colliders);
        let mut colliders = self.colliders.take();

        let movement_step = if movement.length_sqr() == 0.0 {
            movement
        } else {
            // collideBoundingBox
            collision::collect_colliders(w, &source, &entity_colliders, &aabb.expand_towards_vec(movement), &mut colliders);
            collision::collide_with_shapes(movement, &aabb, &colliders)
        };
        let x_collision = movement.x != movement_step.x;
        let y_collision = movement.y != movement_step.y;
        let z_collision = movement.z != movement_step.z;
        let on_ground_after_collision = y_collision && movement.y < 0.0;
        let max_up_step = self.max_up_step();
        let mut result = movement_step;
        if max_up_step > 0.0 && (on_ground_after_collision || self.on_ground) && (x_collision || z_collision) {
            let grounded_aabb = if on_ground_after_collision { aabb.move_by(0.0, movement_step.y, 0.0) } else { aabb };
            let mut step_up_aabb = grounded_aabb.expand_towards(movement.x, max_up_step as f64, movement.z);
            if !on_ground_after_collision {
                step_up_aabb = step_up_aabb.expand_towards(0.0, -(1.0E-5f32) as f64, 0.0);
            }
            colliders.clear();
            collision::collect_colliders(w, &source, &entity_colliders, &step_up_aabb, &mut colliders);
            let step_height_to_skip = movement_step.y as f32;
            let mut heights = std::mem::take(&mut self.step_heights);
            collision::collect_candidate_step_up_heights(&grounded_aabb, &colliders, max_up_step, step_height_to_skip, &mut heights);
            for &candidate in heights.iter() {
                let step_from_ground =
                    collision::collide_with_shapes(Vec3::new(movement.x, candidate as f64, movement.z), &grounded_aabb, &colliders);
                if step_from_ground.horizontal_distance_sqr() > movement_step.horizontal_distance_sqr() {
                    let distance_to_ground = aabb.min_y - grounded_aabb.min_y;
                    result = step_from_ground.subtract3(0.0, distance_to_ground, 0.0);
                    break;
                }
            }
            self.step_heights = heights;
        }
        self.colliders.give(colliders);
        self.entity_boxes = entity_colliders;
        result
    }

    /// `Entity.isFree(xa, ya, za)`
    pub(crate) fn is_free<W: World>(&mut self, w: &W, xa: f64, ya: f64, za: f64) -> bool {
        let bx = self.bb.move_by(xa, ya, za);
        self.no_collision(w, &bx) && !contains_any_liquid(w, self.ver, &bx)
    }

    // ------------------------------------------------------------------
    // block effects
    // ------------------------------------------------------------------

    /// `Entity.applyEffectsFromBlocks()`
    pub(crate) fn apply_effects_from_blocks<W: World>(&mut self, w: &W) {
        self.final_movements_this_tick.clear();
        self.final_movements_this_tick.append(&mut self.movement_this_tick);
        if self.final_movements_this_tick.is_empty() {
            self.final_movements_this_tick.push(Movement {
                from: self.old_position(),
                to: self.position,
                axis_dependent_original_movement: None,
            });
        } else {
            let last_to = self.final_movements_this_tick.last().unwrap().to;
            if last_to.distance_to_sqr(self.position) > (9.9999994E-11f32 as f64) {
                self.final_movements_this_tick.push(Movement {
                    from: last_to,
                    to: self.position,
                    axis_dependent_original_movement: None,
                });
            }
        }
        self.apply_effects_from_final_movements(w);
    }

    /// `Entity.applyEffectsFromBlocksForLastMovements()`: `applyEffectsFromBlocks(finalMovementsThisTick)`
    /// with the list of the last `applyEffectsFromBlocks()` call.
    pub(crate) fn apply_effects_from_blocks_for_last_movements<W: World>(&mut self, w: &W) {
        self.apply_effects_from_final_movements(w);
    }

    /// `Entity.applyEffectsFromBlocks(List<Movement>)` with `finalMovementsThisTick`.
    fn apply_effects_from_final_movements<W: World>(&mut self, w: &W) {
        if self.is_affected_by_blocks() {
            if self.on_ground {
                let effect_pos = self.get_on_pos_legacy(w);
                let effect_state = w.props(w.block_state(effect_pos));
                // Block.stepOn
                if effect_state.kind == BlockKind::Slime {
                    let abs_delta_y = self.delta_movement.y.abs();
                    if abs_delta_y < 0.1 && !self.is_stepping_carefully() {
                        let scale = 0.4 + abs_delta_y * 0.2;
                        self.set_delta_movement(self.delta_movement.multiply(scale, 1.0, scale));
                    }
                }
            }
            let freeze = self.check_inside_blocks(w);
            // insideEffectCollector.applyAndClear: FREEZE -> setIsInPowderSnow(true)
            if freeze && self.is_alive() {
                self.is_in_powder_snow = true;
            }
        }
    }

    /// `Entity.isAffectedByBlocks()`
    #[inline]
    fn is_affected_by_blocks(&self) -> bool {
        !self.removed && !self.no_physics
    }

    /// `Entity.checkInsideBlocks(movements, effectCollector)`; returns whether the
    /// `FREEZE` inside-block effect was collected.
    fn check_inside_blocks<W: World>(&mut self, w: &W) -> bool {
        let mut freeze = false;
        if self.is_affected_by_blocks() {
            self.visited_blocks.clear();
            let n = self.final_movements_this_tick.len();
            for i in 0..n {
                let movement = self.final_movements_this_tick[i];
                let mut pos = movement.from;
                let delta = movement.to.subtract(movement.from);
                let mut max_movement_iterations = 16;
                match movement.axis_dependent_original_movement {
                    Some(original) if delta.length_sqr() > 0.0 => {
                        for axis in golem_math::Direction::axis_step_order(original) {
                            let axis_move = delta.get(axis);
                            if axis_move != 0.0 {
                                let to = pos.relative(axis.positive(), axis_move);
                                max_movement_iterations -=
                                    self.check_inside_blocks_segment(w, pos, to, max_movement_iterations, &mut freeze);
                                pos = to;
                            }
                        }
                    }
                    _ => {
                        max_movement_iterations -=
                            self.check_inside_blocks_segment(w, movement.from, movement.to, 16, &mut freeze);
                    }
                }
                if max_movement_iterations <= 0 {
                    self.check_inside_blocks_segment(w, movement.to, movement.to, 1, &mut freeze);
                }
            }
            self.visited_blocks.clear();
        }
        freeze
    }

    /// `Entity.checkInsideBlocks(from, to, effectCollector, visitedBlocks, maxMovementIterations)`
    fn check_inside_blocks_segment<W: World>(
        &mut self,
        w: &W,
        from: Vec3,
        to: Vec3,
        max_movement_iterations: i32,
        freeze: &mut bool,
    ) -> i32 {
        let deflated_bounding_box_at_target = self.make_bounding_box_at(to).deflate1(1.0E-5f32 as f64);
        let moved_far = from.distance_to_sqr(to) > mth::square(0.9999900000002526);
        let mut iterations = 0;
        let mut visited = std::mem::take(&mut self.visited);
        let mut visited_blocks = std::mem::take(&mut self.visited_blocks);
        clip::for_each_block_intersected_between(from, to, &deflated_bounding_box_at_target, &mut visited, |block, iteration| {
            if !self.is_alive() {
                return false;
            }
            if iteration >= max_movement_iterations {
                return false;
            }
            iterations = iteration;
            let state = w.block_state(block);
            let props = *w.props(state);
            if props.is_air() {
                return true;
            }
            // Only blocks whose entityInside changes simulation state are evaluated; the rest
            // (fire, portals, pressure plates, ...) have no effect on client movement.
            let relevant = matches!(
                props.kind,
                BlockKind::Cobweb | BlockKind::SweetBerryBush | BlockKind::PowderSnow | BlockKind::Honey | BlockKind::BubbleColumn { .. }
            );
            if !relevant {
                return true;
            }
            // state.getEntityInsideCollisionShape(level, pos, this)
            let inside_block = match props.kind {
                BlockKind::PowderSnow => {
                    let ctx = self.collision_ctx();
                    let shape = collision::context_collision_shape(w, &ctx, state, &props, block);
                    if shape.is_empty() || shape.is_block() {
                        true
                    } else {
                        let moved = shape.moved_by(block.x as f64, block.y as f64, block.z as f64);
                        self.collided_with_shape_moving_from(from, to, moved)
                    }
                }
                _ => true,
            };
            // The fluid part of the test only matters for fluid entityInside effects (extinguish /
            // lava ignite), which carry no movement state; `visitedBlocks` is still keyed per block.
            if inside_block && visited_blocks.add(block) {
                let is_precise = moved_far || deflated_bounding_box_at_target.intersects_block(block);
                self.entity_inside(w, &props, block, is_precise, freeze);
            }
            true
        });
        self.visited = visited;
        self.visited_blocks = visited_blocks;
        iterations + 1
    }

    /// `Entity.collidedWithShapeMovingFrom(from, to, aabbs)` with the boxes of a placed shape.
    fn collided_with_shape_moving_from(&self, from: Vec3, to: Vec3, shape: shapes::MovedShape<'_>) -> bool {
        let bounding_box_at_from = self.make_bounding_box_at(from);
        let travel_vector = to.subtract(from);
        let mut hit = false;
        shape.for_each_aabb(|b| {
            if !hit && bounding_box_at_from.collided_along_vector(travel_vector, [b]) {
                hit = true;
            }
        });
        hit
    }

    /// `BlockState.entityInside(level, pos, entity, effectApplier, isPrecise)` for the blocks
    /// that alter movement.
    pub(crate) fn entity_inside<W: World>(&mut self, w: &W, props: &BlockProps, pos: BlockPos, is_precise: bool, freeze: &mut bool) {
        match props.kind {
            BlockKind::Cobweb => {
                // WebBlock.entityInside
                let mut speed_multiplier = Vec3::new(0.25, 0.05f32 as f64, 0.25);
                if self.has_effect(super::Effect::Weaving) {
                    speed_multiplier = Vec3::new(0.5, 0.25, 0.5);
                }
                self.make_stuck_in_block(speed_multiplier);
            }
            BlockKind::SweetBerryBush => {
                // SweetBerryBushBlock.entityInside: entity instanceof LivingEntity (not a fox or bee)
                if self.is_living_body() {
                    self.make_stuck_in_block(Vec3::new(0.8f32 as f64, 0.75, 0.8f32 as f64));
                }
            }
            BlockKind::PowderSnow => {
                // PowderSnowBlock.entityInside: !(entity instanceof LivingEntity) || getInBlockState().is(this)
                let in_state = self.get_in_block_state(w);
                if !self.is_living_body() || w.props(in_state).kind == BlockKind::PowderSnow {
                    self.make_stuck_in_block(Vec3::new(0.9f32 as f64, 1.5, 0.9f32 as f64));
                }
                *freeze = true;
            }
            BlockKind::Honey => {
                // HoneyBlock.entityInside
                if self.honey_is_sliding_down(pos) {
                    self.honey_do_slide_movement();
                }
            }
            BlockKind::BubbleColumn { drag_down } => {
                // BubbleColumnBlock.entityInside
                if is_precise {
                    let above = w.block_state(pos.above());
                    let above_props = w.props(above);
                    // stateAbove.getCollisionShape(level, pos) with an empty context
                    let above_collision_empty = match above_props.kind {
                        BlockKind::PowderSnow => true,
                        _ => collision::block_collision_shape(w, above, above_props, pos.above()).is_empty(),
                    };
                    let nothing_above = above_collision_empty && above_props.fluid.is_empty();
                    if nothing_above {
                        self.on_above_bubble_column(drag_down);
                    } else {
                        self.on_inside_bubble_column(drag_down);
                    }
                }
            }
            _ => {}
        }
    }

    /// `HoneyBlock.isSlidingDown(pos, entity)`
    fn honey_is_sliding_down(&self, pos: BlockPos) -> bool {
        if self.on_ground {
            return false;
        }
        if self.position.y > pos.y as f64 + 0.9375 - 1.0E-7 {
            return false;
        }
        if honey_old_delta_y(self.delta_movement.y) >= -0.08 {
            return false;
        }
        let dx = (pos.x as f64 + 0.5 - self.position.x).abs();
        let dz = (pos.z as f64 + 0.5 - self.position.z).abs();
        // 0.4375 + entity.getBbWidth() / 2.0F
        let overlap_distance = 0.4375 + (self.get_bb_width() / 2.0f32) as f64;
        dx + 1.0E-7 > overlap_distance || dz + 1.0E-7 > overlap_distance
    }

    /// `HoneyBlock.doSlideMovement(entity)`
    fn honey_do_slide_movement(&mut self) {
        let delta_movement = self.delta_movement;
        if honey_old_delta_y(self.delta_movement.y) < -0.13 {
            let horizontal_reduction_factor = -0.05 / honey_old_delta_y(self.delta_movement.y);
            self.set_delta_movement(Vec3::new(
                delta_movement.x * horizontal_reduction_factor,
                honey_new_delta_y(-0.05),
                delta_movement.z * horizontal_reduction_factor,
            ));
        } else {
            self.set_delta_movement(Vec3::new(delta_movement.x, honey_new_delta_y(-0.05), delta_movement.z));
        }
        self.reset_fall_distance();
    }

    /// `Entity.handleOnAboveBubbleColumn` (via `Player.onAboveBubbleColumn`)
    fn on_above_bubble_column(&mut self, drag_down: bool) {
        // AbstractBoat.onAboveBubbleColumn: bubble time is server state, the client only splashes
        if self.abilities.flying || self.body == super::Body::Boat {
            return;
        }
        if self.body == super::Body::Remote {
            match self.remote.bubble {
                super::BubbleRule::Entity => {}
                super::BubbleRule::Ignore => return,
                super::BubbleRule::Projectile => {
                    // Projectile.onAboveBubbleColumn
                    let yd = if drag_down { -0.03 } else { 0.1 };
                    self.set_delta_movement(self.delta_movement.add(0.0, yd, 0.0));
                    return;
                }
            }
        }
        let movement = self.delta_movement;
        let yd = if drag_down { java::max(-0.9, movement.y - 0.03) } else { java::min(1.8, movement.y + 0.1) };
        self.set_delta_movement3(movement.x, yd, movement.z);
    }

    /// `Entity.handleOnInsideBubbleColumn` (via `Player.onInsideBubbleColumn`)
    fn on_inside_bubble_column(&mut self, drag_down: bool) {
        if self.abilities.flying {
            return;
        }
        if self.body == super::Body::Remote {
            match self.remote.bubble {
                super::BubbleRule::Entity => {}
                super::BubbleRule::Ignore => return,
                super::BubbleRule::Projectile => {
                    // Projectile.onInsideBubbleColumn
                    let yd = if drag_down { -0.03 } else { 0.06 };
                    self.set_delta_movement(self.delta_movement.add(0.0, yd, 0.0));
                    self.reset_fall_distance();
                    return;
                }
            }
        }
        let movement = self.delta_movement;
        let yd = if drag_down { java::max(-0.3, movement.y - 0.03) } else { java::min(0.7, movement.y + 0.06) };
        self.set_delta_movement3(movement.x, yd, movement.z);
        self.reset_fall_distance();
    }

    /// `Entity.moveRelative(speed, input)`
    pub(crate) fn move_relative(&mut self, speed: f32, input: Vec3) {
        let delta = get_input_vector(input, speed, self.y_rot);
        self.set_delta_movement(self.delta_movement.add_vec(delta));
    }

    /// `Entity.refreshDimensions()`
    pub(crate) fn refresh_dimensions(&mut self) {
        let new_dim = self.get_dimensions(self.pose);
        self.dimensions = new_dim;
        self.eye_height = new_dim.eye_height;
        self.reapply_position();
        // fudgePositionAfterSizeChange is server side / non-player only
    }

    /// `Entity.setPose(pose)` → `onSyncedDataUpdated(DATA_POSE)` → `refreshDimensions()`
    pub fn set_pose(&mut self, pose: Pose) {
        if self.pose != pose {
            self.pose = pose;
            self.refresh_dimensions();
        }
    }
}

/// `HoneyBlock.getOldDeltaY`
#[inline]
fn honey_old_delta_y(delta_y: f64) -> f64 {
    delta_y / (0.98f32 as f64) + 0.08
}

/// `HoneyBlock.getNewDeltaY`
#[inline]
fn honey_new_delta_y(delta_y: f64) -> f64 {
    (delta_y - 0.08) * (0.98f32 as f64)
}

/// `Entity.getInputVector(input, speed, yRot)`
#[inline]
pub fn get_input_vector(input: Vec3, speed: f32, y_rot: f32) -> Vec3 {
    let length = input.length_sqr();
    if length < 1.0E-7 {
        return Vec3::ZERO;
    }
    let movement = (if length > 1.0 { input.normalize() } else { input }).scale(speed as f64);
    let sin = mth::sinf(y_rot * mth::DEG_TO_RAD);
    let cos = mth::cosf(y_rot * mth::DEG_TO_RAD);
    Vec3::new(
        movement.x * cos as f64 - movement.z * sin as f64,
        movement.y,
        movement.z * cos as f64 + movement.x * sin as f64,
    )
}

/// `LevelReader.containsAnyLiquid(box)`
pub(crate) fn contains_any_liquid<W: World>(w: &W, ver: Ver, bx: &AABB) -> bool {
    let x0 = mth::floor(bx.min_x);
    let y0 = mth::floor(bx.min_y);
    let z0 = mth::floor(bx.min_z);
    // 26.3: `findBlocksIn(box)` scans BlockPos.containing(min)..=BlockPos.containing(max);
    // before: floor(min)..ceil(max) exclusive.
    let (x1, y1, z1) = if ver >= Ver::V26_3 {
        (mth::floor(bx.max_x) + 1, mth::floor(bx.max_y) + 1, mth::floor(bx.max_z) + 1)
    } else {
        (mth::ceil(bx.max_x), mth::ceil(bx.max_y), mth::ceil(bx.max_z))
    };
    for x in x0..x1 {
        for y in y0..y1 {
            for z in z0..z1 {
                if !w.fluid_state(BlockPos::new(x, y, z)).is_empty() {
                    return true;
                }
            }
        }
    }
    false
}
