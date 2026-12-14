//! Port of `net.minecraft.world.entity.player.Player` (movement related parts).

use golem_math::direction::Axis;
use golem_math::{java, mth, BlockPos, Vec3, AABB};

use super::{GameMode, LocalPlayer, MoverType, Pose};
use crate::attributes::Attribute;
use crate::world::World;

impl LocalPlayer {
    /// `Player.isSpectator()`
    #[inline(always)]
    pub fn is_spectator(&self) -> bool {
        self.info_game_mode == GameMode::Spectator
    }

    /// `minecraft.gameMode.isSpectator()` (the local mode)
    #[inline(always)]
    pub(crate) fn is_local_mode_spectator(&self) -> bool {
        self.game_mode == GameMode::Spectator
    }

    /// `Player.isSwimming()`
    #[inline(always)]
    pub fn is_swimming(&self) -> bool {
        !self.abilities.flying && !self.is_spectator() && self.get_shared_flag(4)
    }

    /// `Player.isPushedByFluid()`
    #[inline(always)]
    pub(crate) fn is_pushed_by_fluid(&self) -> bool {
        if self.body == super::Body::Remote {
            return self.remote.pushed_by_fluid;
        }
        !self.abilities.flying
    }

    /// `Player.isAffectedByFluids()`
    #[inline(always)]
    pub(crate) fn is_affected_by_fluids(&self) -> bool {
        !self.abilities.flying
    }

    /// `Player.isImmobile()`
    #[inline(always)]
    pub(crate) fn is_immobile(&self) -> bool {
        self.is_dead_or_dying() || self.is_sleeping()
    }

    /// `Player.isMobilityRestricted()`
    #[inline(always)]
    pub(crate) fn is_mobility_restricted(&self) -> bool {
        self.has_effect(super::Effect::Blindness)
    }

    /// `Player.hasEnoughFoodToDoExhaustiveManoeuvres()`
    #[inline(always)]
    pub(crate) fn has_enough_food_to_do_exhaustive_manoeuvres(&self) -> bool {
        // FoodData.hasEnoughFood(): getFoodLevel() > 6.0F
        self.food_level as f32 > 6.0f32 || self.abilities.mayfly
    }

    /// `Player.getSpeed()`
    #[inline]
    pub fn get_speed(&mut self) -> f32 {
        if self.body == super::Body::Mount {
            // LivingEntity.getSpeed(): the speed travelRidden set
            return self.mount.ridden_speed;
        }
        self.attributes.value(Attribute::MovementSpeed) as f32
    }

    /// `Player.getFlyingSpeed()`
    pub(crate) fn get_flying_speed(&self) -> f32 {
        if self.abilities.flying && !self.is_passenger() {
            if self.is_sprinting() {
                self.abilities.flying_speed * 2.0f32
            } else {
                self.abilities.flying_speed
            }
        } else if self.is_sprinting() {
            0.025999999f32
        } else {
            0.02f32
        }
    }

    /// `Player.updateSwimming()`
    pub(crate) fn update_swimming<W: World>(&mut self, w: &W) {
        if self.abilities.flying {
            self.set_shared_flag(4, false);
        } else {
            self.entity_update_swimming(w);
        }
    }

    /// `Player.canGlide()` / `LivingEntity.canGlide()`
    pub(crate) fn can_glide(&self) -> bool {
        !self.abilities.flying
            && !self.on_ground
            && !self.is_passenger()
            && !self.has_effect(super::Effect::Levitation)
            && self.can_glide_equipment
    }

    /// `Player.tryToStartFallFlying()`
    pub(crate) fn try_to_start_fall_flying(&mut self) -> bool {
        // 26.3: `!isInLiquid()`; before: `!isInWater()`
        let wet = if self.ver >= golem_math::Ver::V26_3 { self.is_in_liquid() } else { self.is_in_water() };
        if !self.is_fall_flying() && self.can_glide() && !wet {
            // startFallFlying()
            self.set_shared_flag(7, true);
            true
        } else {
            false
        }
    }

    /// `Player.makeStuckInBlock(state, speedMultiplier)`
    pub(crate) fn make_stuck_in_block(&mut self, speed_multiplier: Vec3) {
        if !self.abilities.flying {
            // Entity.makeStuckInBlock
            self.reset_fall_distance();
            self.stuck_speed_multiplier = speed_multiplier;
        }
    }

    /// `Player.tick()`
    pub(crate) fn player_tick<W: World>(&mut self, w: &W) {
        self.no_physics = self.is_spectator();
        if self.is_spectator() || self.is_passenger() {
            self.set_on_ground(w, false);
        }
        // takeXpDelay / sleepCounter: no movement state
        self.update_is_underwater();
        self.living_tick(w);
        let nx = mth::clamp(self.position.x, -2.9999999E7, 2.9999999E7);
        let nz = mth::clamp(self.position.z, -2.9999999E7, 2.9999999E7);
        if nx != self.position.x || nz != self.position.z {
            self.set_pos(nx, self.position.y, nz);
        }
        // attack strength / item swap / turtle helmet / cooldowns: no movement state
        self.update_player_pose(w);
    }

    /// `Player.updatePlayerPose()`
    pub(crate) fn update_player_pose<W: World>(&mut self, w: &W) {
        if self.can_player_fit_within_blocks_and_entities_when(w, Pose::Swimming) {
            let desired_pose = self.get_desired_pose();
            let actual_pose = if self.is_spectator()
                || self.is_passenger()
                || self.can_player_fit_within_blocks_and_entities_when(w, desired_pose)
            {
                desired_pose
            } else if self.can_player_fit_within_blocks_and_entities_when(w, Pose::Crouching) {
                Pose::Crouching
            } else {
                Pose::Swimming
            };
            self.set_pose(actual_pose);
        }
    }

    /// `Player.getDesiredPose()`
    fn get_desired_pose(&self) -> Pose {
        if self.is_sleeping() {
            Pose::Sleeping
        } else if self.is_swimming() {
            Pose::Swimming
        } else if self.is_fall_flying() {
            Pose::FallFlying
        } else if self.is_auto_spin_attack() {
            Pose::SpinAttack
        } else if self.is_shift_key_down() && !self.abilities.flying {
            Pose::Crouching
        } else {
            Pose::Standing
        }
    }

    /// `Player.canPlayerFitWithinBlocksAndEntitiesWhen(pose)`
    pub(crate) fn can_player_fit_within_blocks_and_entities_when<W: World>(&mut self, w: &W, pose: Pose) -> bool {
        let bx = self
            .get_dimensions(pose)
            .make_bounding_box(self.position.x, self.position.y, self.position.z)
            .deflate1(1.0E-7);
        self.no_collision(w, &bx)
    }

    /// `Player.aiStep()`
    pub(crate) fn player_ai_step<W: World>(&mut self, w: &W) {
        if self.jump_trigger_time > 0 {
            self.jump_trigger_time -= 1;
        }
        // tickRegeneration / inventory.tick
        if self.abilities.flying && !self.is_passenger() {
            self.reset_fall_distance();
        }
        self.living_ai_step(w);
        // updateSwingTime: animation
        self.y_head_rot = self.y_rot;
        // setSpeed(movement speed attribute);
        // touching entities / experience orbs has no client side movement effect
    }

    /// `Player.travel(input)`
    pub(crate) fn travel<W: World>(&mut self, w: &W, input: Vec3) {
        if self.is_passenger() || self.body != super::Body::Player {
            self.living_travel(w, input);
            return;
        }
        if self.is_swimming() {
            let look_angle_y = self.get_look_angle().y;
            let multiplier = if look_angle_y < -0.2 { 0.085 } else { 0.06 };
            if look_angle_y <= 0.0
                || self.jumping
                || !w
                    .fluid_state(BlockPos::containing(self.position.x, self.position.y + 1.0 - 0.1, self.position.z))
                    .is_empty()
            {
                let movement = self.delta_movement;
                self.set_delta_movement(movement.add(0.0, (look_angle_y - movement.y) * multiplier, 0.0));
            }
        }
        if self.abilities.flying {
            let original_movement_y = self.delta_movement.y;
            self.living_travel(w, input);
            self.set_delta_movement(self.delta_movement.with(Axis::Y, original_movement_y * 0.6));
        } else {
            self.living_travel(w, input);
        }
    }

    /// `Player.maybeBackOffFromEdge(delta, moverType)`
    pub(crate) fn maybe_back_off_from_edge<W: World>(&mut self, w: &W, delta: Vec3, mover_type: MoverType) -> Vec3 {
        if self.body != super::Body::Player {
            // Entity.maybeBackOffFromEdge
            return delta;
        }
        let max_down_step = self.max_up_step();
        if !self.abilities.flying
            && !(delta.y > 0.0)
            && (mover_type == MoverType::SelfMove || mover_type == MoverType::Player)
            && self.is_staying_on_ground_surface()
            && self.is_above_ground(w, max_down_step)
        {
            let mut delta_x = delta.x;
            let mut delta_z = delta.z;
            let step_x = java::signum(delta_x) * 0.05;
            let step_z = java::signum(delta_z) * 0.05;
            while delta_x != 0.0 && self.can_fall_at_least(w, delta_x, 0.0, max_down_step as f64) {
                if delta_x.abs() <= 0.05 {
                    delta_x = 0.0;
                    break;
                }
                delta_x -= step_x;
            }
            while delta_z != 0.0 && self.can_fall_at_least(w, 0.0, delta_z, max_down_step as f64) {
                if delta_z.abs() <= 0.05 {
                    delta_z = 0.0;
                    break;
                }
                delta_z -= step_z;
            }
            while delta_x != 0.0 && delta_z != 0.0 && self.can_fall_at_least(w, delta_x, delta_z, max_down_step as f64) {
                if delta_x.abs() <= 0.05 {
                    delta_x = 0.0;
                } else {
                    delta_x -= step_x;
                }
                if delta_z.abs() <= 0.05 {
                    delta_z = 0.0;
                } else {
                    delta_z -= step_z;
                }
            }
            Vec3::new(delta_x, delta.y, delta_z)
        } else {
            delta
        }
    }

    /// `Player.isAboveGround(maxDownStep)`
    fn is_above_ground<W: World>(&mut self, w: &W, max_down_step: f32) -> bool {
        self.on_ground
            || self.fall_distance < max_down_step as f64
                && !self.can_fall_at_least(w, 0.0, 0.0, max_down_step as f64 - self.fall_distance)
    }

    /// `Player.canFallAtLeast(deltaX, deltaZ, minHeight)`
    fn can_fall_at_least<W: World>(&mut self, w: &W, delta_x: f64, delta_z: f64, min_height: f64) -> bool {
        let bb = self.bb;
        let bx = AABB::new(
            bb.min_x + 1.0E-7 + delta_x,
            bb.min_y - min_height - 1.0E-7,
            bb.min_z + 1.0E-7 + delta_z,
            bb.max_x - 1.0E-7 + delta_x,
            bb.min_y,
            bb.max_z - 1.0E-7 + delta_z,
        );
        self.no_collision(w, &bx)
    }
}
