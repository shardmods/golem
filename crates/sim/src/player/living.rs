//! Port of `net.minecraft.world.entity.LivingEntity` (movement related parts).

use golem_math::{java, mth, Vec3, Ver};

use super::{default_dimensions, Dimensions, Effect, LocalPlayer, MoverType, Pose};
use crate::attributes::{sprinting_modifier, Attribute};
use crate::world::{flags, BlockKind, FluidKind, World};

impl LocalPlayer {
    /// `LivingEntity.getAttributeValue(attribute)`
    #[inline(always)]
    pub fn get_attribute_value(&mut self, a: Attribute) -> f64 {
        self.attributes.value(a)
    }

    /// `LivingEntity.getScale()`
    #[inline]
    pub fn get_scale(&mut self) -> f32 {
        self.attributes.value(Attribute::Scale) as f32
    }

    /// `LivingEntity.getDimensions(pose)` (`Avatar.getDefaultDimensions`)
    pub fn get_dimensions(&mut self, pose: Pose) -> Dimensions {
        if pose == Pose::Sleeping {
            default_dimensions(Pose::Sleeping)
        } else {
            default_dimensions(pose).scale(self.get_scale())
        }
    }

    /// `LivingEntity.getScale()` without touching the attribute cache state observable to the
    /// simulation (for the integration layer's attachment math).
    pub fn scale_now(&self) -> f32 {
        let mut inst = self.attributes.instance(Attribute::Scale).clone();
        inst.value() as f32
    }

    /// `LivingEntity.maxUpStep()`
    #[inline]
    pub fn max_up_step(&mut self) -> f32 {
        if matches!(self.body, super::Body::Boat | super::Body::Remote) {
            // Entity.maxUpStep()
            return 0.0;
        }
        let max_up_step = self.attributes.value(Attribute::StepHeight) as f32;
        if self.body == super::Body::Mount {
            // getControllingPassenger() instanceof Player ? Math.max(maxUpStep, 1.0F) : maxUpStep
            return java::maxf(max_up_step, 1.0);
        }
        max_up_step
    }

    /// `LivingEntity.isDeadOrDying()`
    #[inline(always)]
    pub fn is_dead_or_dying(&self) -> bool {
        self.health <= 0.0
    }

    /// `LivingEntity.isSleeping()`
    #[inline(always)]
    pub fn is_sleeping(&self) -> bool {
        self.sleeping_pos.is_some()
    }

    /// `LivingEntity.isAutoSpinAttack()`
    #[inline(always)]
    pub fn is_auto_spin_attack(&self) -> bool {
        self.auto_spin_attack
    }

    /// `LivingEntity.setSprinting(boolean)`
    pub fn set_sprinting(&mut self, sprinting: bool) {
        self.set_shared_flag(3, sprinting);
        let m = sprinting_modifier();
        let speed = self.attributes.instance_mut(Attribute::MovementSpeed);
        speed.remove_modifier(m.id);
        if sprinting {
            speed.add_transient_modifier(m);
        }
    }

    /// `LivingEntity.getEntityBounciness()`
    #[inline]
    pub(crate) fn get_entity_bounciness(&mut self) -> f64 {
        if matches!(self.body, super::Body::Boat | super::Body::Remote) {
            // Entity.getEntityBounciness()
            return 0.0;
        }
        self.attributes.value(Attribute::Bounciness)
    }

    /// `Entity.getGravity()` with `LivingEntity.getDefaultGravity()`
    #[inline]
    pub(crate) fn get_gravity(&mut self) -> f64 {
        if self.no_gravity {
            0.0
        } else if self.body == super::Body::Boat {
            // AbstractBoat.getDefaultGravity()
            0.04
        } else if self.body == super::Body::Remote {
            self.remote.gravity
        } else {
            self.attributes.value(Attribute::Gravity)
        }
    }

    /// `LivingEntity.getEffectiveGravity()`
    pub(crate) fn get_effective_gravity(&mut self) -> f64 {
        let is_falling = self.delta_movement.y <= 0.0;
        if is_falling && self.has_effect(Effect::SlowFalling) {
            java::min(self.get_gravity(), 0.01)
        } else {
            self.get_gravity()
        }
    }

    /// `LivingEntity.computeModifiedFriction(friction, modifier)`
    #[inline]
    fn compute_modified_friction(friction: f32, modifier: f32) -> f32 {
        mth::clampf(1.0f32 - (1.0f32 - friction) * modifier, 0.0, 1.0)
    }

    /// `LivingEntity.getAirDrag()` (`omnidirectionalAirMover()` is false for players)
    pub(crate) fn get_air_drag(&mut self) -> f32 {
        if self.body == super::Body::Boat {
            // AbstractBoat.getAirDrag()
            return 1.0;
        }
        if self.body == super::Body::Remote {
            return self.remote.air_drag;
        }
        Self::compute_modified_friction(0.98, self.attributes.value(Attribute::AirDragModifier) as f32)
    }

    /// `Player.getBlockSpeedFactor()` → `LivingEntity.getBlockSpeedFactor()`
    pub(crate) fn get_block_speed_factor<W: World>(&mut self, w: &W) -> f32 {
        // Player: !abilities.flying && !isFallFlying() ? super.getBlockSpeedFactor() : 1.0F
        if self.abilities.flying || self.is_fall_flying() {
            return 1.0;
        }
        mth::lerpf(self.attributes.value(Attribute::MovementEfficiency) as f32, self.entity_get_block_speed_factor(w), 1.0)
    }

    /// `LivingEntity.getJumpPower()`
    fn get_jump_power<W: World>(&mut self, w: &W) -> f32 {
        self.get_jump_power_scaled(w, 1.0)
    }

    /// `LivingEntity.getJumpPower(multiplier)`
    pub(crate) fn get_jump_power_scaled<W: World>(&mut self, w: &W, multiplier: f32) -> f32 {
        // (float)getAttributeValue(JUMP_STRENGTH) * multiplier * getBlockJumpFactor() + getJumpBoostPower()
        self.attributes.value(Attribute::JumpStrength) as f32 * multiplier * self.get_block_jump_factor(w) + self.get_jump_boost_power()
    }

    /// `LivingEntity.getJumpBoostPower()`
    fn get_jump_boost_power(&self) -> f32 {
        match self.effect_amplifier(Effect::JumpBoost) {
            Some(amp) => 0.1f32 * (amp as f32 + 1.0f32),
            None => 0.0,
        }
    }

    /// `LivingEntity.jumpFromGround()`
    pub fn jump_from_ground<W: World>(&mut self, w: &W) {
        let jump_power = self.get_jump_power(w);
        if !(jump_power <= 1.0E-5f32) {
            let movement = self.delta_movement;
            self.set_delta_movement3(movement.x, java::max(jump_power as f64, movement.y), movement.z);
            if self.is_sprinting() {
                let angle = self.y_rot * mth::DEG_TO_RAD;
                // new Vec3(-Mth.sin(angle) * 0.2, 0.0, Mth.cos(angle) * 0.2)
                self.add_delta_movement(Vec3::new((-mth::sinf(angle)) as f64 * 0.2, 0.0, mth::cosf(angle) as f64 * 0.2));
            }
        }
    }

    /// `LivingEntity.goDownInWater()`
    pub(crate) fn go_down_in_water(&mut self) {
        self.set_delta_movement(self.delta_movement.add(0.0, -0.04f32 as f64, 0.0));
    }

    /// `LivingEntity.jumpInLiquid(tag)`
    fn jump_in_liquid(&mut self) {
        self.set_delta_movement(self.delta_movement.add(0.0, 0.04f32 as f64, 0.0));
    }

    /// `LivingEntity.isInShallowFluid(tag)`
    fn is_in_shallow_fluid(&self, kind: FluidKind) -> bool {
        self.get_fluid_height(kind) <= self.get_fluid_jump_threshold()
    }

    /// `Player.onClimbable()` → `LivingEntity.onClimbable()`
    pub fn on_climbable<W: World>(&mut self, w: &W) -> bool {
        if self.body == super::Body::Mount {
            // AbstractHorse.onClimbable()
            return false;
        }
        // Player: abilities.flying ? false : super.onClimbable()
        if self.abilities.flying {
            return false;
        }
        if self.is_spectator() {
            return false;
        }
        let ladder_check_pos = self.block_position;
        let state = self.get_in_block_state(w);
        let props = w.props(state);
        if self.is_fall_flying() && props.has(flags::CAN_GLIDE_THROUGH) {
            false
        } else if props.has(flags::CLIMBABLE) {
            self.last_climbable_pos = Some(ladder_check_pos);
            true
        } else if let BlockKind::Trapdoor { open, facing } = props.kind {
            // trapdoorUsableAsLadder
            if !open {
                return false;
            }
            let below = w.props(w.block_state(ladder_check_pos.below()));
            if matches!(below.kind, BlockKind::Ladder { facing: ladder_facing } if ladder_facing == facing) {
                self.last_climbable_pos = Some(ladder_check_pos);
                true
            } else {
                false
            }
        } else {
            false
        }
    }

    /// `LivingEntity.checkFallDamage(ya, onGround, onState, pos)` + `Entity.checkFallDamage`
    pub(crate) fn check_fall_damage<W: World>(&mut self, w: &W, ya: f64, on_ground: bool) {
        if self.body == super::Body::Mount && self.mount.stands_on_lava && self.is_in_lava() {
            // Strider.checkFallDamage: in lava only the fall distance resets
            self.reset_fall_distance();
            return;
        }
        if self.body == super::Body::Boat {
            // AbstractBoat.checkFallDamage (the boat itself is never a passenger here)
            self.boat_last_yd = self.delta_movement.y;
            if on_ground {
                self.reset_fall_distance();
            } else if w.fluid_state(self.block_position.below()).kind != crate::world::FluidKind::Water && ya < 0.0 {
                self.fall_distance -= (ya as f32) as f64;
            }
            return;
        }
        if !self.is_in_water() {
            self.update_fluid_interaction(w);
        }
        // Entity.checkFallDamage
        if !self.is_in_water() && ya < 0.0 {
            self.fall_distance -= (ya as f32) as f64;
        }
        if on_ground {
            // onState.getBlock().fallOn(...): damage / sounds only on the client
            self.reset_fall_distance();
        }
        if on_ground {
            self.last_climbable_pos = None;
        }
    }

    // ------------------------------------------------------------------
    // baseTick / tick
    // ------------------------------------------------------------------

    /// `LivingEntity.baseTick()`
    pub(crate) fn living_base_tick<W: World>(&mut self, w: &W) {
        if self.first_tick {
            if let Some(bed) = self.sleeping_pos {
                // setPosToBed
                self.set_pos(bed.x as f64 + 0.5, bed.y as f64 + 0.6875, bed.z as f64 + 0.5);
            }
        }
        self.entity_base_tick(w);
        // hurtTime / invulnerableTime: no movement state
        if self.is_dead_or_dying() {
            // LocalPlayer.tickDeath
            self.death_time += 1;
            if self.death_time == 20 {
                self.removed = true;
            }
        }
        // tickEffects(): client side only ticks durations
        if self.ver < Ver::V26_3 {
            // 26.3 dropped this (the old rotation is taken in Entity.commonTick only)
            self.y_rot_o = self.y_rot;
            self.x_rot_o = self.x_rot;
        }
    }

    /// `LivingEntity.tick()`
    pub(crate) fn living_tick<W: World>(&mut self, w: &W) {
        // Entity.tick() -> baseTick()
        self.living_base_tick(w);
        // updatingUsingItem / updateSwimAmount: item and animation state
        if !self.removed {
            self.ai_step(w);
        }
        // body rotation (tickHeadTurn) is render state; the rotation "range checks" keep
        // yRotO/xRotO within half a turn of the current rotation.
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
        if self.is_fall_flying() {
            self.fall_fly_ticks += 1;
        } else {
            self.fall_fly_ticks = 0;
        }
        if self.is_sleeping() {
            self.set_x_rot(0.0);
        }
        self.refresh_dirty_attributes();
    }

    /// `LivingEntity.refreshDirtyAttributes()` → `onAttributeUpdated`
    pub(crate) fn refresh_dirty_attributes(&mut self) {
        if self.attributes.take_update(Attribute::Scale) {
            self.refresh_dimensions();
        }
        if self.attributes.take_update(Attribute::MaxHealth) {
            let max = self.attributes.value(Attribute::MaxHealth) as f32;
            if self.health > max {
                self.health = max;
            }
        }
        self.attributes.clear_updates();
    }

    // ------------------------------------------------------------------
    // aiStep
    // ------------------------------------------------------------------

    /// `LivingEntity.aiStep()`
    pub(crate) fn living_ai_step<W: World>(&mut self, w: &W) {
        if self.no_jump_delay > 0 {
            self.no_jump_delay -= 1;
        }
        // isInterpolating(): the local player is never interpolated; canSimulateMovement() is true.
        let movement = self.delta_movement;
        let mut dx = movement.x;
        let mut dy = movement.y;
        let mut dz = movement.z;
        // this.is(EntityTypes.PLAYER)
        if movement.horizontal_distance_sqr() < 9.0E-6 {
            dx = 0.0;
            dz = 0.0;
        }
        if movement.y.abs() < 0.003 {
            dy = 0.0;
        }
        self.set_delta_movement3(dx, dy, dz);
        self.apply_input();
        if self.is_immobile() {
            self.jumping = false;
            self.xxa = 0.0;
            self.zza = 0.0;
        }
        // --- jump ---
        if self.jumping && self.is_affected_by_fluids() {
            let fluid_height = if self.is_in_lava() {
                self.get_fluid_height(FluidKind::Lava)
            } else {
                self.get_fluid_height(FluidKind::Water)
            };
            let in_water_and_has_fluid_height = self.is_in_water() && fluid_height > 0.0;
            let fluid_jump_threshold = self.get_fluid_jump_threshold();
            if !in_water_and_has_fluid_height || self.on_ground && !(fluid_height > fluid_jump_threshold) {
                if !self.is_in_lava() || self.on_ground && self.is_in_shallow_fluid(FluidKind::Lava) {
                    if (self.on_ground || in_water_and_has_fluid_height && fluid_height <= fluid_jump_threshold)
                        && self.no_jump_delay == 0
                    {
                        self.jump_from_ground(w);
                        self.no_jump_delay = 10;
                    }
                } else {
                    self.jump_in_liquid();
                }
            } else {
                self.jump_in_liquid();
            }
        } else {
            self.no_jump_delay = 0;
        }
        // --- travel ---
        if self.is_fall_flying() {
            // updateFallFlying(): client side only checkFallDistanceAccumulation()
            self.check_fall_distance_accumulation();
        }
        let before_travel_box = self.bb;
        let input = Vec3::new(self.xxa as f64, self.yya as f64, self.zza as f64);
        if self.has_effect(Effect::SlowFalling) || self.has_effect(Effect::Levitation) {
            self.reset_fall_distance();
        }
        // canSimulateMovement() && isEffectiveAi()
        self.travel(w, input);
        // isLocalInstanceAuthoritative()
        self.apply_effects_from_blocks(w);
        // calculateEntityAnimation: render state
        // --- push ---
        if self.auto_spin_attack_ticks > 0 {
            self.auto_spin_attack_ticks -= 1;
            self.check_auto_spin_attack(w, &before_travel_box);
        }
        self.push_entities(w);
    }

    /// `LivingEntity.checkAutoSpinAttack(old, current)` (client side part)
    fn check_auto_spin_attack<W: World>(&mut self, w: &W, old: &golem_math::AABB) {
        let minmax = old.minmax(&self.bb);
        // level().getEntities(this, minmax): a living entity in the swept box ends the spin attack
        if w.any_living_entity_in(&minmax) {
            self.auto_spin_attack_ticks = 0;
            self.set_delta_movement(self.delta_movement.scale(-0.2));
        } else if self.horizontal_collision {
            self.auto_spin_attack_ticks = 0;
        }
    }

    /// `LivingEntity.pushEntities()`.
    ///
    /// On the client `EntitySelector.pushableBy` only accepts the local player as the
    /// *pushed* entity, so the local player's own `pushEntities()` never finds anything.
    /// The local player is pushed from the `pushEntities()` / boat ticks of *other*
    /// entities; the integration layer reports those through [`LocalPlayer::push_by_entity`]
    /// at the point in the tick where that entity is ticked.
    #[inline(always)]
    fn push_entities<W: World>(&mut self, _w: &W) {}

    /// `Entity.push(Entity entity)` with `this` = the local player and `entity` = another
    /// entity at (`other_x`, `other_z`) whose client-side tick found the player in its
    /// bounding box (`other.doPush(player)` → `player.push(other)`).
    pub fn push_by_entity<W: World>(&mut self, w: &W, other_x: f64, other_z: f64, other_no_physics: bool) {
        if !other_no_physics && !self.no_physics {
            let mut xa = other_x - self.position.x;
            let mut za = other_z - self.position.z;
            let mut dd = mth::abs_max(xa, za);
            if dd >= (0.01f32 as f64) {
                dd = dd.sqrt();
                xa /= dd;
                za /= dd;
                let mut pow = 1.0 / dd;
                if pow > 1.0 {
                    pow = 1.0;
                }
                xa *= pow;
                za *= pow;
                xa *= 0.05f32 as f64;
                za *= 0.05f32 as f64;
                // !this.isVehicle() && this.isPushable()
                if self.is_pushable(w) {
                    self.push(-xa, 0.0, -za);
                }
            }
        }
    }

    /// `LivingEntity.isPushable()`
    pub fn is_pushable<W: World>(&mut self, w: &W) -> bool {
        self.is_alive() && !self.is_spectator() && !self.on_climbable(w)
    }

    // ------------------------------------------------------------------
    // travel
    // ------------------------------------------------------------------

    /// `LivingEntity.travel(input)`
    pub(crate) fn living_travel<W: World>(&mut self, w: &W, input: Vec3) {
        // shouldTravelInFluid(level.getFluidState(blockPosition())): ... && !canStandOnFluid(fluid)
        let stands_on_fluid = self.body == super::Body::Mount
            && self.mount.stands_on_lava
            && w.fluid_state(self.block_position).kind == FluidKind::Lava;
        if (self.is_in_water() || self.is_in_lava()) && self.is_affected_by_fluids() && !stands_on_fluid {
            self.travel_in_fluid(w, input);
        } else if self.is_fall_flying() {
            self.travel_fall_flying(w, input);
        } else {
            self.travel_in_air(w, input);
        }
    }

    /// `LivingEntity.travelInAir(input)`
    fn travel_in_air<W: World>(&mut self, w: &W, input: Vec3) {
        let pos_below = self.get_block_pos_below_that_affects_my_movement(w);
        let block_friction = if !self.on_ground {
            1.0f32
        } else if self.ver == Ver::V26_1 {
            // 26.1.x: no friction modifier attribute
            w.props(w.block_state(pos_below)).friction
        } else {
            Self::compute_modified_friction(
                w.props(w.block_state(pos_below)).friction,
                self.attributes.value(Attribute::FrictionModifier) as f32,
            )
        };
        let movement = self.handle_relative_friction_and_calculate_movement(w, input, block_friction);
        let mut movement_y = movement.y;
        if let Some(amp) = self.effect_amplifier(Effect::Levitation) {
            movement_y += (0.05 * (amp + 1) as f64 - movement.y) * 0.2;
        } else {
            // `!level.isClientSide() || level.hasChunkAt(posBelow)`: `ClientLevel.hasChunk` returns
            // true unconditionally, so the "unloaded chunk" branches (-0.1 / 0.0) are unreachable
            // on the client and gravity always applies.
            movement_y -= self.get_effective_gravity();
        }
        // shouldDiscardFriction() is false for players
        if self.ver == Ver::V26_1 {
            // 26.1.x: float friction = blockFriction * 0.91F; verticalFriction = 0.98F
            let friction = block_friction * 0.91f32;
            self.set_delta_movement3(movement.x * friction as f64, movement_y * (0.98f32 as f64), movement.z * friction as f64);
            return;
        }
        let entity_air_drag_modifier = self.attributes.value(Attribute::AirDragModifier) as f32;
        let air_drag = Self::compute_modified_friction(0.91, entity_air_drag_modifier);
        let friction = block_friction * air_drag;
        let vertical_friction = Self::compute_modified_friction(0.98, entity_air_drag_modifier);
        self.set_delta_movement3(movement.x * friction as f64, movement_y * vertical_friction as f64, movement.z * friction as f64);
    }

    /// `LivingEntity.travelInFluid(input)`
    fn travel_in_fluid<W: World>(&mut self, w: &W, input: Vec3) {
        let is_falling = self.delta_movement.y <= 0.0;
        let old_y = self.position.y;
        let base_gravity = self.get_effective_gravity();
        if self.is_in_water() {
            self.travel_in_water(w, input, base_gravity, is_falling, old_y);
            // floatInWaterWhileRidden(): is(CAN_FLOAT_WHILE_RIDDEN) && isVehicle() && ...
            if self.body == super::Body::Mount
                && self.mount.float_while_ridden
                && self.mount.is_vehicle
                && self.get_fluid_height(FluidKind::Water) > self.get_fluid_jump_threshold()
            {
                self.set_delta_movement(self.delta_movement.add(0.0, 0.04f32 as f64, 0.0));
            }
        } else {
            self.travel_in_lava(w, input, base_gravity, is_falling, old_y);
        }
    }

    /// `LivingEntity.travelInWater`
    fn travel_in_water<W: World>(&mut self, w: &W, input: Vec3, base_gravity: f64, is_falling: bool, old_y: f64) {
        // getWaterSlowDown(): 0.8F, per class for mounts
        let water_slow_down = if self.body == super::Body::Mount { self.mount.water_slow_down } else { 0.8f32 };
        let mut slow_down = if self.is_sprinting() { 0.9f32 } else { water_slow_down };
        let mut speed = 0.02f32;
        let mut water_walker = self.attributes.value(Attribute::WaterMovementEfficiency) as f32;
        if !self.on_ground {
            water_walker *= 0.5f32;
        }
        if water_walker > 0.0 {
            slow_down += (0.54600006f32 - slow_down) * water_walker;
            speed += (self.get_speed() - speed) * water_walker;
        }
        if self.has_effect(Effect::DolphinsGrace) {
            slow_down = 0.96f32;
        }
        self.move_relative(speed, input);
        self.move_(w, MoverType::SelfMove, self.delta_movement);
        let mut movement = self.delta_movement;
        if self.horizontal_collision && self.on_climbable(w) {
            movement = Vec3::new(movement.x, 0.2, movement.z);
        }
        movement = movement.multiply(slow_down as f64, 0.8f32 as f64, slow_down as f64);
        let adjusted = self.get_fluid_falling_adjusted_movement(base_gravity, is_falling, movement);
        self.set_delta_movement(adjusted);
        self.jump_out_of_fluid(w, old_y);
    }

    /// `LivingEntity.travelInLava`
    fn travel_in_lava<W: World>(&mut self, w: &W, input: Vec3, base_gravity: f64, is_falling: bool, old_y: f64) {
        self.move_relative(0.02, input);
        self.move_(w, MoverType::SelfMove, self.delta_movement);
        if self.is_in_shallow_fluid(FluidKind::Lava) {
            self.set_delta_movement(self.delta_movement.multiply(0.5, 0.8f32 as f64, 0.5));
            let movement = self.get_fluid_falling_adjusted_movement(base_gravity, is_falling, self.delta_movement);
            self.set_delta_movement(movement);
        } else {
            self.set_delta_movement(self.delta_movement.scale(0.5));
        }
        if base_gravity != 0.0 {
            self.set_delta_movement(self.delta_movement.add(0.0, -base_gravity / 4.0, 0.0));
        }
        self.jump_out_of_fluid(w, old_y);
    }

    /// `LivingEntity.jumpOutOfFluid(oldY)`
    fn jump_out_of_fluid<W: World>(&mut self, w: &W, old_y: f64) {
        let movement = self.delta_movement;
        if self.horizontal_collision
            && self.is_free(w, movement.x, movement.y + (0.6f32 as f64) - self.position.y + old_y, movement.z)
        {
            self.set_delta_movement3(movement.x, 0.3f32 as f64, movement.z);
        }
    }

    /// `LivingEntity.getFluidFallingAdjustedMovement`
    fn get_fluid_falling_adjusted_movement(&self, base_gravity: f64, is_falling: bool, movement: Vec3) -> Vec3 {
        if base_gravity != 0.0 && !self.is_sprinting() {
            let yd = if is_falling && (movement.y - 0.005).abs() >= 0.003 && (movement.y - base_gravity / 16.0).abs() < 0.003 {
                -0.003
            } else {
                movement.y - base_gravity / 16.0
            };
            Vec3::new(movement.x, yd, movement.z)
        } else {
            movement
        }
    }

    /// `LivingEntity.travelFallFlying(input)`
    fn travel_fall_flying<W: World>(&mut self, w: &W, input: Vec3) {
        if self.on_climbable(w) {
            self.travel_in_air(w, input);
            // stopFallFlying(): setSharedFlag(7, true); setSharedFlag(7, false)
            self.set_shared_flag(7, false);
        } else {
            let last_movement = self.delta_movement;
            let updated = self.update_fall_flying_movement(last_movement);
            self.set_delta_movement(updated);
            self.move_(w, MoverType::SelfMove, self.delta_movement);
            // handleFallFlyingCollisions: server side
        }
    }

    /// `LivingEntity.updateFallFlyingMovement(movement)`
    fn update_fall_flying_movement(&mut self, mut movement: Vec3) -> Vec3 {
        let look_angle = self.get_look_angle();
        let lean_angle = self.x_rot * mth::DEG_TO_RAD;
        let look_hor_length = (look_angle.x * look_angle.x + look_angle.z * look_angle.z).sqrt();
        let move_hor_length = movement.horizontal_distance();
        let gravity = self.get_effective_gravity();
        let lift_force = mth::square(java::cos(self.jvm_math, lean_angle as f64));
        movement = movement.add(0.0, gravity * (-1.0 + lift_force * 0.75), 0.0);
        if movement.y < 0.0 && look_hor_length > 0.0 {
            let convert = movement.y * -0.1 * lift_force;
            movement =
                movement.add(look_angle.x * convert / look_hor_length, convert, look_angle.z * convert / look_hor_length);
        }
        if lean_angle < 0.0 && look_hor_length > 0.0 {
            let convert = move_hor_length * (-mth::sinf(lean_angle)) as f64 * 0.04;
            movement = movement.add(
                -look_angle.x * convert / look_hor_length,
                convert * 3.2,
                -look_angle.z * convert / look_hor_length,
            );
        }
        if look_hor_length > 0.0 {
            movement = movement.add(
                (look_angle.x / look_hor_length * move_hor_length - movement.x) * 0.1,
                0.0,
                (look_angle.z / look_hor_length * move_hor_length - movement.z) * 0.1,
            );
        }
        movement.multiply(0.99f32 as f64, 0.98f32 as f64, 0.99f32 as f64)
    }

    /// `LivingEntity.handleRelativeFrictionAndCalculateMovement(input, friction)`
    fn handle_relative_friction_and_calculate_movement<W: World>(&mut self, w: &W, input: Vec3, friction: f32) -> Vec3 {
        let speed = self.get_friction_influenced_speed(friction);
        self.move_relative(speed, input);
        let on_climbable = self.handle_on_climbable(w, self.delta_movement);
        self.set_delta_movement(on_climbable);
        self.move_(w, MoverType::SelfMove, self.delta_movement);
        let mut movement = self.delta_movement;
        if (self.horizontal_collision || self.jumping)
            && (self.on_climbable(w) || self.was_in_powder_snow && self.leather_boots)
        {
            movement = Vec3::new(movement.x, 0.2, movement.z);
        }
        movement
    }

    /// `LivingEntity.handleOnClimbable(delta)`
    fn handle_on_climbable<W: World>(&mut self, w: &W, mut delta: Vec3) -> Vec3 {
        if self.on_climbable(w) {
            self.reset_fall_distance();
            let xd = mth::clamp(delta.x, -0.15f32 as f64, 0.15f32 as f64);
            let zd = mth::clamp(delta.z, -0.15f32 as f64, 0.15f32 as f64);
            let mut yd = java::max(delta.y, -0.15f32 as f64);
            let in_state = self.get_in_block_state(w);
            if yd < 0.0 && !w.props(in_state).has(flags::SCAFFOLDING) && self.is_suppressing_sliding_down_ladder() {
                yd = 0.0;
            }
            delta = Vec3::new(xd, yd, zd);
        }
        delta
    }

    /// `LivingEntity.getFrictionInfluencedSpeed(blockFriction)`
    fn get_friction_influenced_speed(&mut self, block_friction: f32) -> f32 {
        if self.on_ground {
            // 26.2+ only scales when blockFriction > 0.6; 26.1.x always does.
            if self.ver == Ver::V26_1 || block_friction as f64 > 0.6 {
                self.get_speed() * (0.21600002f32 / (block_friction * block_friction * block_friction))
            } else {
                self.get_speed()
            }
        } else if self.body == super::Body::Mount {
            // LivingEntity.getFlyingSpeed(): getControllingPassenger() instanceof Player ? getSpeed() * 0.1F : 0.02F
            self.get_speed() * 0.1f32
        } else {
            self.get_flying_speed()
        }
    }

    /// Version marker so callers can branch (`Mth.length(float, float)` changed in 26.3).
    #[inline]
    pub(crate) fn ver(&self) -> Ver {
        self.ver
    }
}
