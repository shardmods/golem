//! Port of `net.minecraft.client.player.LocalPlayer`.

use golem_math::direction::{Axis, AxisDirection};
use golem_math::{java, mth, BlockPos, Direction, Vec2, Vec3, AABB};

use super::{Effect, LocalPlayer, MoverType, Pose, UseEffects};
use crate::attributes::Attribute;
use crate::collision;
use crate::output::{Out, PlayerCommand};
use crate::world::World;

impl LocalPlayer {
    /// One client game tick for the player: [`Self::tick_non_passenger`] followed, on 26.3,
    /// by [`Self::send_changes`] (which 26.3 runs after all entities and block entities
    /// have ticked; use the two calls separately if other packets must be interleaved).
    pub fn client_tick<W: World>(&mut self, w: &W) {
        self.tick_non_passenger(w);
        if self.ver >= golem_math::Ver::V26_3 {
            self.send_changes();
        }
    }

    /// `ClientLevel.tickNonPassenger(player)`.
    ///
    /// Up to 26.2 this also sends the tick's input / sprint / movement packets
    /// (`LocalPlayer.tick`). On 26.3 those moved to `LocalPlayer.sendChanges()`, called from
    /// `Minecraft.tick` after `tickEntities()` and `tickBlockEntities()`: see
    /// [`Self::send_changes`].
    pub fn tick_non_passenger<W: World>(&mut self, w: &W) {
        // 26.3: Entity.commonTick() (setOldPosAndRot, interpolate, tickCount++)
        self.set_old_pos_and_rot();
        self.tick_count = self.tick_count.wrapping_add(1);
        self.tick(w);
    }

    /// `ClientLevel.tickPassenger(vehicle, player)` up to and including the player's own
    /// `rideTick()`, except `vehicle.positionRider(player)`, which the integration layer (owner
    /// of the vehicle) applies right after this returns. On 26.3 the caller must also call
    /// [`Self::send_changes`] after all entities have ticked.
    pub fn ride_tick<W: World>(&mut self, w: &W) {
        self.set_old_pos_and_rot();
        self.tick_count = self.tick_count.wrapping_add(1);
        // Entity.rideTick()
        self.set_delta_movement(Vec3::ZERO);
        self.tick(w);
        // LivingEntity.rideTick()
        self.reset_fall_distance();
        // LocalPlayer.rideTick()
        self.hands_busy = false;
        if self.vehicle.map(|v| v.controls_boat).unwrap_or(false) {
            let k = self.input.key_presses;
            self.hands_busy |= k.left || k.right || k.forward || k.backward;
        }
    }

    /// `LocalPlayer.tick()`
    pub fn tick<W: World>(&mut self, w: &W) {
        if !self.client_loaded {
            return;
        }
        // dropSpamThrottler.tick(); AbstractClientPlayer.tick(): clientAvatarState (render state)
        self.player_tick(w);
        if self.ver < golem_math::Ver::V26_3 {
            self.send_changes_inner();
        }
    }

    /// `LocalPlayer.sendChanges()` (26.3+). A no-op on earlier versions, where
    /// `LocalPlayer.tick()` sends these packets itself.
    pub fn send_changes(&mut self) {
        if self.ver >= golem_math::Ver::V26_3 && self.client_loaded && !self.removed {
            self.send_changes_inner();
        }
    }

    fn send_changes_inner(&mut self) {
        if self.last_sent_input != self.input.key_presses {
            self.out.push(Out::PlayerInput(self.input.key_presses));
            self.last_sent_input = self.input.key_presses;
        }
        if let Some(v) = self.vehicle {
            self.out.push(Out::MoveRot {
                y_rot: self.y_rot,
                x_rot: self.x_rot,
                on_ground: self.on_ground,
                horizontal_collision: self.horizontal_collision,
            });
            // Entity vehicle = getRootVehicle(); if (vehicle != this && vehicle.isLocalInstanceAuthoritative())
            if v.authoritative {
                self.out.push(Out::MoveVehicle { x: v.x, y: v.y, z: v.z, y_rot: v.y_rot, x_rot: v.x_rot, on_ground: v.on_ground });
                self.send_is_sprinting_if_needed();
            }
        } else {
            self.send_position();
        }
    }

    /// `LocalPlayer.sendPosition()`
    fn send_position(&mut self) {
        self.send_is_sprinting_if_needed();
        if self.is_controlled_camera() {
            let delta_x = self.position.x - self.x_last;
            let delta_y = self.position.y - self.y_last;
            let delta_z = self.position.z - self.z_last;
            let delta_y_rot = (self.y_rot - self.y_rot_last) as f64;
            let delta_x_rot = (self.x_rot - self.x_rot_last) as f64;
            self.position_reminder += 1;
            let moved =
                mth::length_squared3(delta_x, delta_y, delta_z) > mth::square(2.0E-4) || self.position_reminder >= 20;
            let rot = delta_y_rot != 0.0 || delta_x_rot != 0.0;
            let (x, y, z) = (self.position.x, self.position.y, self.position.z);
            let (on_ground, horizontal_collision) = (self.on_ground, self.horizontal_collision);
            if moved && rot {
                self.out.push(Out::MovePosRot { x, y, z, y_rot: self.y_rot, x_rot: self.x_rot, on_ground, horizontal_collision });
            } else if moved {
                self.out.push(Out::MovePos { x, y, z, on_ground, horizontal_collision });
            } else if rot {
                self.out.push(Out::MoveRot { y_rot: self.y_rot, x_rot: self.x_rot, on_ground, horizontal_collision });
            } else if self.last_on_ground != self.on_ground || self.last_horizontal_collision != self.horizontal_collision {
                self.out.push(Out::MoveStatusOnly { on_ground, horizontal_collision });
            }
            if moved {
                self.x_last = self.position.x;
                self.y_last = self.position.y;
                self.z_last = self.position.z;
                self.position_reminder = 0;
            }
            if rot {
                self.y_rot_last = self.y_rot;
                self.x_rot_last = self.x_rot;
            }
            self.last_on_ground = self.on_ground;
            self.last_horizontal_collision = self.horizontal_collision;
            self.auto_jump_enabled = self.options.auto_jump;
        }
    }

    /// `LocalPlayer.sendIsSprintingIfNeeded()`
    fn send_is_sprinting_if_needed(&mut self) {
        let is_sprinting = self.is_sprinting();
        if is_sprinting != self.was_sprinting {
            let action = if is_sprinting { PlayerCommand::StartSprinting } else { PlayerCommand::StopSprinting };
            self.out.push(Out::PlayerCommand { action, data: 0 });
            self.was_sprinting = is_sprinting;
        }
    }

    /// `LocalPlayer.onUpdateAbilities()`
    fn on_update_abilities(&mut self) {
        self.out.push(Out::PlayerAbilities { flying: self.abilities.flying });
    }

    /// `LocalPlayer.isShiftKeyDown()`
    #[inline(always)]
    pub fn is_shift_key_down(&self) -> bool {
        self.input.key_presses.shift
    }

    /// `player.input.keyPresses = keys` without a tick (rigs and golden replays).
    pub fn set_key_presses(&mut self, keys: crate::input::Input) {
        self.input.key_presses = keys;
    }

    /// `Entity.isSteppingCarefully()`
    #[inline(always)]
    pub(crate) fn is_stepping_carefully(&self) -> bool {
        self.is_shift_key_down()
    }

    /// `Entity.isSuppressingBounce()`
    #[inline(always)]
    pub(crate) fn is_suppressing_bounce(&self) -> bool {
        self.is_shift_key_down()
    }

    /// `Player.isStayingOnGroundSurface()`
    #[inline(always)]
    pub(crate) fn is_staying_on_ground_surface(&self) -> bool {
        self.is_shift_key_down()
    }

    /// `LocalPlayer.isSuppressingSlidingDownLadder()`
    #[inline(always)]
    pub(crate) fn is_suppressing_sliding_down_ladder(&self) -> bool {
        !self.abilities.flying && self.is_shift_key_down()
    }

    /// `LocalPlayer.isCrouching()`
    #[inline(always)]
    pub fn is_crouching(&self) -> bool {
        self.crouching
    }

    /// `LocalPlayer.isMovingSlowly()`
    #[inline(always)]
    pub fn is_moving_slowly(&self) -> bool {
        self.is_crouching() || self.is_visually_crawling()
    }

    /// `LocalPlayer.isUnderWater()`
    #[inline(always)]
    pub fn is_under_water(&self) -> bool {
        self.was_underwater
    }

    /// `LocalPlayer.updateIsUnderwater()` (`Player.updateIsUnderwater`)
    pub(crate) fn update_is_underwater(&mut self) -> bool {
        self.was_underwater = self.is_eye_in_water();
        self.was_underwater
    }

    /// `LocalPlayer.isUsingItem()`
    #[inline(always)]
    pub fn is_using_item(&self) -> bool {
        self.started_using_item
    }

    /// `LocalPlayer.startUsingItem(hand)` with the item's `USE_EFFECTS` component
    /// (`UseEffects::DEFAULT` when absent).
    pub fn start_using_item(&mut self, use_effects: UseEffects) {
        if !self.is_using_item() {
            self.started_using_item = true;
            self.use_effects = use_effects;
        }
    }

    /// `LocalPlayer.stopUsingItem()`
    pub fn stop_using_item(&mut self) {
        self.started_using_item = false;
        self.use_effects = UseEffects::DEFAULT;
    }

    /// `LocalPlayer.isSlowDueToUsingItem()`
    #[inline]
    fn is_slow_due_to_using_item(&self) -> bool {
        self.is_using_item() && !self.use_effects.can_sprint
    }

    /// `LocalPlayer.isControlledCamera()`
    #[inline(always)]
    fn is_controlled_camera(&self) -> bool {
        self.controlled_camera
    }

    /// `LocalPlayer.applyInput()`
    pub(crate) fn apply_input(&mut self) {
        if self.is_controlled_camera() {
            let modified_input = self.modify_input(self.input.move_vector);
            self.xxa = modified_input.x;
            self.zza = modified_input.y;
            self.jumping = self.input.key_presses.jump;
            // yBob / xBob: render state
        } else {
            // LivingEntity.applyInput
            self.xxa *= 0.98f32;
            self.zza *= 0.98f32;
        }
    }

    /// `LocalPlayer.modifyInput(input)`
    fn modify_input(&mut self, input: Vec2) -> Vec2 {
        if input.length_squared() == 0.0 {
            return input;
        }
        let mut new_input = input.scale(0.98f32);
        if self.is_using_item() && !self.is_passenger() {
            new_input = new_input.scale(self.use_effects.speed_multiplier);
        }
        if self.is_moving_slowly() {
            let sneaking_movement_factor = self.attributes.value(Attribute::SneakingSpeed) as f32;
            new_input = new_input.scale(sneaking_movement_factor);
        }
        modify_input_speed_for_square_movement(new_input)
    }

    /// `LocalPlayer.moveTowardsClosestSpace(x, z)`
    fn move_towards_closest_space<W: World>(&mut self, w: &W, x: f64, z: f64) {
        let pos = BlockPos::containing(x, self.position.y, z);
        if self.suffocates_at(w, pos) {
            let xd = x - pos.x as f64;
            let zd = z - pos.z as f64;
            let mut dir: Option<Direction> = None;
            let mut closest = f64::MAX;
            for direction in [Direction::West, Direction::East, Direction::North, Direction::South] {
                let axis_distance = direction.axis().choose(xd, 0.0, zd);
                let distance_to_edge =
                    if direction.axis_direction() == AxisDirection::Positive { 1.0 - axis_distance } else { axis_distance };
                if distance_to_edge < closest && !self.suffocates_at(w, pos.relative(direction)) {
                    closest = distance_to_edge;
                    dir = Some(direction);
                }
            }
            if let Some(dir) = dir {
                let old_movement = self.delta_movement;
                if dir.axis() == Axis::X {
                    self.set_delta_movement3(0.1 * dir.step_x() as f64, old_movement.y, old_movement.z);
                } else {
                    self.set_delta_movement3(old_movement.x, old_movement.y, 0.1 * dir.step_z() as f64);
                }
            }
        }
    }

    /// `LocalPlayer.suffocatesAt(pos)`
    fn suffocates_at<W: World>(&self, w: &W, pos: BlockPos) -> bool {
        let bb = self.bb;
        let test_area =
            AABB::new(pos.x as f64, bb.min_y, pos.z as f64, pos.x as f64 + 1.0, bb.max_y, pos.z as f64 + 1.0).deflate1(1.0E-7);
        collision::collides_with_suffocating_block(w, &self.collision_ctx(), &test_area)
    }

    /// `LocalPlayer.aiStep()`
    pub(crate) fn ai_step<W: World>(&mut self, w: &W) {
        if self.sprint_trigger_time > 0 {
            self.sprint_trigger_time -= 1;
        }
        // portal transition effect / processPortalCooldown: no movement state

        let was_jumping = self.input.key_presses.jump;
        let was_shift_key_down = self.input.key_presses.shift;
        let has_forward_impulse = self.input.has_forward_impulse();
        self.crouching = !self.abilities.flying
            && !self.is_swimming()
            && !self.is_passenger()
            && self.can_player_fit_within_blocks_and_entities_when(w, Pose::Crouching)
            && (self.is_shift_key_down()
                || !self.is_sleeping() && !self.can_player_fit_within_blocks_and_entities_when(w, Pose::Standing));
        // this.input.tick()
        self.input.tick(self.keys);
        let mut was_auto_jump = false;
        if self.auto_jump_time > 0 {
            self.auto_jump_time -= 1;
            was_auto_jump = true;
            self.input.make_jump();
        }
        if !self.no_physics {
            let off = (self.get_bb_width() as f64) * 0.35;
            self.move_towards_closest_space(w, self.position.x - off, self.position.z + off);
            self.move_towards_closest_space(w, self.position.x - off, self.position.z - off);
            self.move_towards_closest_space(w, self.position.x + off, self.position.z - off);
            self.move_towards_closest_space(w, self.position.x + off, self.position.z + off);
        }
        if was_shift_key_down || self.is_slow_due_to_using_item() && !self.is_passenger() || self.input.key_presses.backward {
            self.sprint_trigger_time = 0;
        }
        if self.can_start_sprinting() {
            if !has_forward_impulse {
                if self.sprint_trigger_time > 0 {
                    self.set_sprinting(true);
                } else {
                    self.sprint_trigger_time = self.options.sprint_window;
                }
            }
            if self.input.key_presses.sprint {
                self.set_sprinting(true);
            }
        }
        if self.is_sprinting() {
            if self.is_swimming() {
                if self.should_stop_swim_sprinting() {
                    self.set_sprinting(false);
                }
            } else if self.should_stop_run_sprinting() {
                self.set_sprinting(false);
            }
        }
        let mut just_toggled_creative_flight = false;
        if self.abilities.mayfly {
            if self.is_local_mode_spectator() {
                // minecraft.gameMode.isSpectator()
                if !self.abilities.flying {
                    self.abilities.flying = true;
                    just_toggled_creative_flight = true;
                    self.on_update_abilities();
                }
            } else if !was_jumping && self.input.key_presses.jump && !was_auto_jump {
                if self.jump_trigger_time == 0 {
                    self.jump_trigger_time = 7;
                } else if !self.is_swimming() && (self.vehicle.is_none() || self.jumpable_vehicle().is_some()) {
                    self.abilities.flying = !self.abilities.flying;
                    if self.abilities.flying && self.on_ground {
                        self.jump_from_ground(w);
                    }
                    just_toggled_creative_flight = true;
                    self.on_update_abilities();
                    self.jump_trigger_time = 0;
                }
            }
        }
        if self.input.key_presses.jump
            && !just_toggled_creative_flight
            && !was_jumping
            && !self.on_climbable(w)
            && self.try_to_start_fall_flying()
        {
            self.out.push(Out::PlayerCommand { action: PlayerCommand::StartFallFlying, data: 0 });
        }
        self.was_fall_flying = self.is_fall_flying();
        if self.is_in_water() && self.input.key_presses.shift && self.is_affected_by_fluids() {
            self.go_down_in_water();
        }
        // waterVisionTime: render state
        if self.abilities.flying && self.is_controlled_camera() {
            let mut input_ya = 0i32;
            if self.input.key_presses.shift {
                input_ya -= 1;
            }
            if self.input.key_presses.jump {
                input_ya += 1;
            }
            if input_ya != 0 {
                // inputYa * abilities.getFlyingSpeed() * 3.0F  (float arithmetic)
                let dy = input_ya as f32 * self.abilities.flying_speed * 3.0f32;
                self.set_delta_movement(self.delta_movement.add(0.0, dy as f64, 0.0));
            }
        }
        // PlayerRideableJumping jumpableVehicle = this.jumpableVehicle();
        match self.jumpable_vehicle() {
            Some(0) => {
                if self.jump_riding_ticks < 0 {
                    self.jump_riding_ticks += 1;
                    if self.jump_riding_ticks == 0 {
                        self.jump_riding_scale = 0.0;
                    }
                }
                if was_jumping && !self.input.key_presses.jump {
                    self.jump_riding_ticks = -10;
                    let power = mth::floorf(self.jump_riding_scale * 100.0f32);
                    // jumpableVehicle.onPlayerJump(power)
                    self.ride_jump = Some(power);
                    // sendRidingJump()
                    self.out.push(Out::PlayerCommand { action: PlayerCommand::StartRidingJump, data: power });
                } else if !was_jumping && self.input.key_presses.jump {
                    self.jump_riding_ticks = 0;
                    self.jump_riding_scale = 0.0;
                } else if was_jumping {
                    self.jump_riding_ticks += 1;
                    if self.jump_riding_ticks < 10 {
                        self.jump_riding_scale = self.jump_riding_ticks as f32 * 0.1f32;
                    } else {
                        self.jump_riding_scale = 0.8f32 + 2.0f32 / (self.jump_riding_ticks - 9) as f32 * 0.1f32;
                    }
                }
            }
            _ => self.jump_riding_scale = 0.0,
        }
        self.player_ai_step(w);
        if self.on_ground && self.abilities.flying && !self.is_local_mode_spectator() {
            self.abilities.flying = false;
            self.on_update_abilities();
        }
    }

    /// `LocalPlayer.shouldStopRunSprinting()`
    fn should_stop_run_sprinting(&self) -> bool {
        !self.is_sprinting_possible(self.abilities.flying)
            || !self.input.has_forward_impulse()
            || self.horizontal_collision && !self.minor_horizontal_collision
    }

    /// `LocalPlayer.shouldStopSwimSprinting()`
    fn should_stop_swim_sprinting(&self) -> bool {
        !self.is_sprinting_possible(true)
            || !self.is_in_water()
            || !self.input.has_forward_impulse() && !self.on_ground && !self.input.key_presses.shift
    }

    /// `LocalPlayer.jumpableVehicle()`: `Some(getJumpCooldown())` when the controlled vehicle
    /// is a `PlayerRideableJumping` that can jump.
    #[inline]
    fn jumpable_vehicle(&self) -> Option<i32> {
        self.vehicle.and_then(|v| v.jump_cooldown)
    }

    /// `LocalPlayer.getJumpRidingScale()`
    #[inline]
    pub fn get_jump_riding_scale(&self) -> f32 {
        self.jump_riding_scale
    }

    /// `LocalPlayer.isSprintingPossible(allowedInShallowWater)`
    fn is_sprinting_possible(&self, allowed_in_shallow_water: bool) -> bool {
        !self.is_mobility_restricted()
            && match self.vehicle {
                // vehicleCanSprint(getVehicle()): vehicle.canSprint() && vehicle.isLocalInstanceAuthoritative()
                Some(v) => v.can_sprint && v.authoritative,
                None => self.has_enough_food_to_do_exhaustive_manoeuvres(),
            }
            && (allowed_in_shallow_water || !self.is_in_shallow_water())
    }

    /// `LocalPlayer.canStartSprinting()`
    fn can_start_sprinting(&self) -> bool {
        !self.is_sprinting()
            && self.input.has_forward_impulse()
            && self.is_sprinting_possible(self.abilities.flying)
            && !self.is_slow_due_to_using_item()
            && (!self.is_fall_flying() || self.is_under_water())
            && (!self.is_moving_slowly() || self.is_under_water())
    }

    /// `entity.move(MoverType.SHULKER_BOX, delta)` (`ShulkerBoxBlockEntity.moveCollidedEntities`: an
    /// opening lid pushes the entities it sweeps over).
    pub fn shulker_box_push<W: World>(&mut self, w: &W, delta: Vec3) {
        self.move_(w, MoverType::ShulkerBox, delta);
    }

    /// `player.move(MoverType.SELF, delta)` from outside the tick (`TridentItem.releaseUsing`: the
    /// riptide lift off the ground).
    pub fn move_self<W: World>(&mut self, w: &W, delta: Vec3) {
        self.move_(w, MoverType::SelfMove, delta);
    }

    /// `LocalPlayer.move(moverType, delta)`
    pub(crate) fn move_<W: World>(&mut self, w: &W, mover_type: MoverType, delta: Vec3) {
        if self.body != super::Body::Player {
            // Entity.move
            self.entity_move(w, mover_type, delta);
            return;
        }
        let prev_x = self.position.x;
        let prev_z = self.position.z;
        self.entity_move(w, mover_type, delta);
        let delta_x = (self.position.x - prev_x) as f32;
        let delta_z = (self.position.z - prev_z) as f32;
        self.update_auto_jump(w, delta_x, delta_z);
        // addWalkedDistance(Mth.length(deltaX, deltaZ) * 0.6F): render state
        let _ = mth::length2f_ver(self.ver(), delta_x, delta_z);
    }

    /// `LocalPlayer.isHorizontalCollisionMinor(movement)`
    pub(crate) fn is_horizontal_collision_minor(&self, movement: Vec3) -> bool {
        if self.body != super::Body::Player {
            // Entity.isHorizontalCollisionMinor
            return false;
        }
        let y_rot_in_radians = self.y_rot * mth::DEG_TO_RAD;
        let y_rot_sin = mth::sinf(y_rot_in_radians) as f64;
        let y_rot_cos = mth::cosf(y_rot_in_radians) as f64;
        let global_xa = self.xxa as f64 * y_rot_cos - self.zza as f64 * y_rot_sin;
        let global_za = self.zza as f64 * y_rot_cos + self.xxa as f64 * y_rot_sin;
        let a_length_squared = mth::square(global_xa) + mth::square(global_za);
        let movement_length_squared = mth::square(movement.x) + mth::square(movement.z);
        if !(a_length_squared < (1.0E-5f32 as f64)) && !(movement_length_squared < (1.0E-5f32 as f64)) {
            let dot_product = global_xa * movement.x + global_za * movement.z;
            let angle = java::acos(dot_product / (a_length_squared * movement_length_squared).sqrt());
            angle < (0.13962634f32 as f64)
        } else {
            false
        }
    }

    /// `LocalPlayer.canAutoJump()`
    fn can_auto_jump<W: World>(&self, w: &W) -> bool {
        self.auto_jump_enabled
            && self.auto_jump_time <= 0
            && self.on_ground
            && !self.is_staying_on_ground_surface()
            && !self.is_passenger()
            && self.input.move_vector.length_squared() > 0.0
            && self.get_block_jump_factor(w) as f64 >= 1.0
    }

    /// `LocalPlayer.updateAutoJump(xa, za)`
    fn update_auto_jump<W: World>(&mut self, w: &W, xa: f32, za: f32) {
        if !self.can_auto_jump(w) {
            return;
        }
        let move_begin = self.position;
        let move_end = move_begin.add(xa as f64, 0.0, za as f64);
        let mut move_diff = Vec3::new(xa as f64, 0.0, za as f64);
        let current_speed = self.get_speed();
        let mut move_dist_sq = move_diff.length_sqr() as f32;
        if move_dist_sq <= 0.001f32 {
            let mv = self.input.move_vector;
            let input_xa = current_speed * mv.x;
            let input_za = current_speed * mv.y;
            let sin = mth::sinf(self.y_rot * mth::DEG_TO_RAD);
            let cos = mth::cosf(self.y_rot * mth::DEG_TO_RAD);
            move_diff = Vec3::new((input_xa * cos - input_za * sin) as f64, move_diff.y, (input_za * cos + input_xa * sin) as f64);
            move_dist_sq = move_diff.length_sqr() as f32;
            if move_dist_sq <= 0.001f32 {
                return;
            }
        }
        let move_dist_inverted = mth::inv_sqrtf(move_dist_sq);
        let move_dir = move_diff.scale(move_dist_inverted as f64);
        let facing_dir3 = self.get_forward();
        let facing_vs_moving_dot_product2 = (facing_dir3.x * move_dir.x + facing_dir3.z * move_dir.z) as f32;
        if facing_vs_moving_dot_product2 < -0.15f32 {
            return;
        }
        let ctx = self.collision_ctx();
        let shape_empty = |pos: BlockPos| {
            let state = w.block_state(pos);
            collision::context_collision_shape(w, &ctx, state, w.props(state), pos).is_empty()
        };
        let mut ceiling_pos = BlockPos::containing(self.position.x, self.bb.max_y, self.position.z);
        if !shape_empty(ceiling_pos) {
            return;
        }
        ceiling_pos = ceiling_pos.above();
        if !shape_empty(ceiling_pos) {
            return;
        }
        let mut jump_height = 1.2f32;
        if let Some(amp) = self.effect_amplifier(Effect::JumpBoost) {
            jump_height += (amp + 1) as f32 * 0.75f32;
        }
        let look_ahead_dist = java::maxf(current_speed * 7.0f32, 1.0f32 / move_dist_inverted);
        let mut seg_begin = move_begin;
        let mut seg_end = move_end.add_vec(move_dir.scale(look_ahead_dist as f64));
        let player_width = self.get_bb_width();
        let player_height = self.get_bb_height();
        let test_box = AABB::from_corners(seg_begin, seg_end.add(0.0, player_height as f64, 0.0)).inflate(
            player_width as f64,
            0.0,
            player_width as f64,
        );
        seg_begin = seg_begin.add(0.0, 0.51f32 as f64, 0.0);
        seg_end = seg_end.add(0.0, 0.51f32 as f64, 0.0);
        let right_dir = move_dir.cross(Vec3::new(0.0, 1.0, 0.0));
        let right_offset = right_dir.scale((player_width * 0.5f32) as f64);
        let left_seg_begin = seg_begin.subtract(right_offset);
        let left_seg_end = seg_end.subtract(right_offset);
        let right_seg_begin = seg_begin.add_vec(right_offset);
        let right_seg_end = seg_end.add_vec(right_offset);

        // level().getCollisions(this, testBox) flat-mapped to toAabbs()
        let mut entity_boxes = std::mem::take(&mut self.entity_boxes);
        collision::entity_collisions(w, &test_box, &mut entity_boxes);
        let mut obstacle_height = f32::from_bits(1); // Float.MIN_VALUE
        let mut bail = false;
        let self_y = self.position.y;
        let mut on_box = |bx: AABB| -> bool {
            // returns false to stop iterating
            if bx.intersects_segment_box(left_seg_begin, left_seg_end) || bx.intersects_segment_box(right_seg_begin, right_seg_end) {
                obstacle_height = bx.max_y as f32;
                let obstacle_shape_center = bx.center();
                let obstacle_block_pos = BlockPos::containing_vec(obstacle_shape_center);
                let mut steps = 1;
                while (steps as f32) < jump_height {
                    let above_pos1 = obstacle_block_pos.above_n(steps);
                    let above_state = w.block_state(above_pos1);
                    let block_shape = collision::context_collision_shape(w, &ctx, above_state, w.props(above_state), above_pos1);
                    if !block_shape.is_empty() {
                        // (float)blockShape.max(Axis.Y) + abovePos1.getY()
                        obstacle_height = block_shape.max(Axis::Y) as f32 + above_pos1.y as f32;
                        if obstacle_height as f64 - self_y > jump_height as f64 {
                            bail = true;
                            return false;
                        }
                    }
                    if steps > 1 {
                        ceiling_pos = ceiling_pos.above();
                        if !shape_empty(ceiling_pos) {
                            bail = true;
                            return false;
                        }
                    }
                    steps += 1;
                }
                return false;
            }
            true
        };
        let mut go = true;
        for e in entity_boxes.iter() {
            // Shapes.create(entityBox).toAabbs()
            if !on_box(*e) {
                go = false;
                break;
            }
        }
        if go {
            collision::for_each_block_collision(w, &ctx, &test_box, false, |_, shape| {
                let mut cont = true;
                shape.for_each_aabb(|b| {
                    if cont && !on_box(b) {
                        cont = false;
                    }
                });
                cont
            });
        }
        self.entity_boxes = entity_boxes;
        if bail {
            return;
        }
        if obstacle_height != f32::from_bits(1) {
            let ydelta = (obstacle_height as f64 - self.position.y) as f32;
            if !(ydelta <= 0.5f32) && !(ydelta > jump_height) {
                self.auto_jump_time = 1;
            }
        }
    }
}

/// `LocalPlayer.modifyInputSpeedForSquareMovement(input)`
fn modify_input_speed_for_square_movement(input: Vec2) -> Vec2 {
    let length = input.length();
    if length <= 0.0 {
        return input;
    }
    let direction = input.scale(1.0f32 / length);
    let distance_to_unit_square = distance_to_unit_square(direction);
    let modified_length = java::minf(length * distance_to_unit_square, 1.0);
    direction.scale(modified_length)
}

/// `LocalPlayer.distanceToUnitSquare(direction)`
fn distance_to_unit_square(direction: Vec2) -> f32 {
    let direction_x = direction.x.abs();
    let direction_y = direction.y.abs();
    let tan = if direction_y > direction_x { direction_x / direction_y } else { direction_y / direction_x };
    mth::sqrt(1.0f32 + mth::squaref(tan))
}
