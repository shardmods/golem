//! Server-driven state changes, as `ClientPacketListener` applies them to the local player.

use golem_math::{mth, BlockPos, Vec3};

use super::{Abilities, Effect, GameMode, LocalPlayer, Pose, VehicleState};
use crate::attributes::{Attribute, Modifier};
use crate::input::Input;
use crate::output::Out;
use crate::world::World;

/// `net.minecraft.world.entity.Relative` flags of a `ClientboundPlayerPositionPacket`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Relative(pub u32);

impl Relative {
    pub const X: u32 = 1 << 0;
    pub const Y: u32 = 1 << 1;
    pub const Z: u32 = 1 << 2;
    pub const Y_ROT: u32 = 1 << 3;
    pub const X_ROT: u32 = 1 << 4;
    pub const DELTA_X: u32 = 1 << 5;
    pub const DELTA_Y: u32 = 1 << 6;
    pub const DELTA_Z: u32 = 1 << 7;
    pub const ROTATE_DELTA: u32 = 1 << 8;

    #[inline(always)]
    pub fn contains(self, flag: u32) -> bool {
        self.0 & flag != 0
    }
}

/// `PositionMoveRotation`
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TeleportChange {
    pub position: Vec3,
    pub delta_movement: Vec3,
    pub y_rot: f32,
    pub x_rot: f32,
}

/// `PositionMoveRotation.calculateAbsolute(source, change, relatives)`
pub fn calculate_absolute(source: TeleportChange, change: TeleportChange, relatives: Relative) -> TeleportChange {
    let offset_x = if relatives.contains(Relative::X) { source.position.x } else { 0.0 };
    let offset_y = if relatives.contains(Relative::Y) { source.position.y } else { 0.0 };
    let offset_z = if relatives.contains(Relative::Z) { source.position.z } else { 0.0 };
    let offset_y_rot = if relatives.contains(Relative::Y_ROT) { source.y_rot } else { 0.0 };
    let offset_x_rot = if relatives.contains(Relative::X_ROT) { source.x_rot } else { 0.0 };
    let absolute_position =
        Vec3::new(offset_x + change.position.x, offset_y + change.position.y, offset_z + change.position.z);
    let absolute_y_rot = offset_y_rot + change.y_rot;
    let absolute_x_rot = mth::clampf(offset_x_rot + change.x_rot, -90.0, 90.0);
    let mut rotated_current_movement = source.delta_movement;
    if relatives.contains(Relative::ROTATE_DELTA) {
        let diff_y_rot = source.y_rot - absolute_y_rot;
        let diff_x_rot = source.x_rot - absolute_x_rot;
        // (float)Math.toRadians(diff): diff * (PI / 180) in double
        rotated_current_movement = rotated_current_movement.x_rot((diff_x_rot as f64 * 0.017453292519943295) as f32);
        rotated_current_movement = rotated_current_movement.y_rot((diff_y_rot as f64 * 0.017453292519943295) as f32);
    }
    let calc = |current: f64, delta_change: f64, flag: u32| {
        if relatives.contains(flag) {
            current + delta_change
        } else {
            delta_change
        }
    };
    let absolute_delta_movement = Vec3::new(
        calc(rotated_current_movement.x, change.delta_movement.x, Relative::DELTA_X),
        calc(rotated_current_movement.y, change.delta_movement.y, Relative::DELTA_Y),
        calc(rotated_current_movement.z, change.delta_movement.z, Relative::DELTA_Z),
    );
    TeleportChange { position: absolute_position, delta_movement: absolute_delta_movement, y_rot: absolute_y_rot, x_rot: absolute_x_rot }
}

impl LocalPlayer {
    /// `ClientPacketListener.handleMovePlayer(ClientboundPlayerPositionPacket)`:
    /// applies the teleport and queues `AcceptTeleportation` + `MovePlayer.PosRot`.
    pub fn handle_move_player(&mut self, id: i32, change: TeleportChange, relatives: Relative) {
        if !self.is_passenger() {
            // setValuesFromPositionPacket(change, relatives, player, false)
            let current = TeleportChange {
                position: self.position,
                // getKnownMovement()
                delta_movement: self.delta_movement,
                y_rot: self.y_rot,
                x_rot: self.x_rot,
            };
            let new_values = calculate_absolute(current, change, relatives);
            self.set_pos_vec(new_values.position);
            self.set_delta_movement(new_values.delta_movement);
            self.set_y_rot(new_values.y_rot);
            self.set_x_rot(new_values.x_rot);
            let current_interpolation = TeleportChange {
                position: self.old_position(),
                delta_movement: Vec3::ZERO,
                y_rot: self.y_rot_o,
                x_rot: self.x_rot_o,
            };
            let interpolation_values = calculate_absolute(current_interpolation, change, relatives);
            self.xo = interpolation_values.position.x;
            self.yo = interpolation_values.position.y;
            self.zo = interpolation_values.position.z;
            self.y_rot_o = interpolation_values.y_rot;
            self.x_rot_o = interpolation_values.x_rot;
        }
        if self.ver >= golem_math::Ver::V26_3 {
            self.out.push(Out::AcceptTeleportationAt {
                id,
                x: self.position.x,
                y: self.position.y,
                z: self.position.z,
                y_rot: self.y_rot,
                x_rot: self.x_rot,
            });
        } else {
            self.out.push(Out::AcceptTeleportation { id });
            self.out.push(Out::MovePosRot {
                x: self.position.x,
                y: self.position.y,
                z: self.position.z,
                y_rot: self.y_rot,
                x_rot: self.x_rot,
                on_ground: false,
                horizontal_collision: false,
            });
        }
    }

    /// `setValuesFromPositionPacket(change, relatives, player, false)` on its own (a teleport
    /// addressed to a vehicle the player was just removed from).
    pub fn set_values_from_position_packet(&mut self, change: TeleportChange, relatives: Relative) {
        let current = TeleportChange { position: self.position, delta_movement: self.delta_movement, y_rot: self.y_rot, x_rot: self.x_rot };
        let new_values = calculate_absolute(current, change, relatives);
        self.set_pos_vec(new_values.position);
        self.set_delta_movement(new_values.delta_movement);
        self.set_y_rot(new_values.y_rot);
        self.set_x_rot(new_values.x_rot);
        let current_interpolation = TeleportChange { position: self.old_position(), delta_movement: Vec3::ZERO, y_rot: self.y_rot_o, x_rot: self.x_rot_o };
        let iv = calculate_absolute(current_interpolation, change, relatives);
        self.xo = iv.position.x;
        self.yo = iv.position.y;
        self.zo = iv.position.z;
        self.y_rot_o = iv.y_rot;
        self.x_rot_o = iv.x_rot;
    }

    /// Entity data update of `DATA_HEALTH_ID` for the local player.
    pub fn handle_health_data(&mut self, health: f32) {
        self.health = health;
    }

    /// `Entity.startRiding` / `removeVehicle` for the local player: the vehicle changed
    /// (`None` = dismounted; `LocalPlayer.removeVehicle` clears `handsBusy`).
    pub fn set_vehicle(&mut self, vehicle: Option<VehicleState>) {
        if vehicle.is_none() {
            self.hands_busy = false;
        }
        self.vehicle = vehicle;
    }

    /// `ClientPacketListener.handleRotatePlayer(ClientboundPlayerRotationPacket)`
    pub fn handle_rotate_player(&mut self, y_rot: f32, relative_y: bool, x_rot: f32, relative_x: bool) {
        let mut relatives = 0;
        if relative_y {
            relatives |= Relative::Y_ROT;
        }
        if relative_x {
            relatives |= Relative::X_ROT;
        }
        let current = TeleportChange { position: self.position, delta_movement: self.delta_movement, y_rot: self.y_rot, x_rot: self.x_rot };
        let change = TeleportChange { y_rot, x_rot, ..current };
        let new_values = calculate_absolute(current, change, Relative(relatives));
        self.set_y_rot(new_values.y_rot);
        self.set_x_rot(new_values.x_rot);
        // setOldRot()
        self.y_rot_o = self.y_rot;
        self.x_rot_o = self.x_rot;
        self.out.push(Out::MoveRot { y_rot: self.y_rot, x_rot: self.x_rot, on_ground: false, horizontal_collision: false });
    }

    /// `handleSetEntityMotion` for the local player: `entity.lerpMotion(movement)`.
    pub fn handle_set_entity_motion(&mut self, movement: Vec3) {
        self.set_delta_movement(movement);
    }

    /// `handleExplosion`: `packet.playerKnockback().ifPresent(player::addDeltaMovement)`.
    pub fn handle_explosion_knockback(&mut self, knockback: Vec3) {
        self.add_delta_movement(knockback);
    }

    /// `handlePlayerAbilities(ClientboundPlayerAbilitiesPacket)`
    pub fn handle_player_abilities(
        &mut self,
        invulnerable: bool,
        flying: bool,
        can_fly: bool,
        instabuild: bool,
        flying_speed: f32,
        walking_speed: f32,
    ) {
        self.abilities.flying = flying;
        self.abilities.instabuild = instabuild;
        self.abilities.invulnerable = invulnerable;
        self.abilities.mayfly = can_fly;
        self.abilities.flying_speed = flying_speed;
        self.abilities.walking_speed = walking_speed;
    }

    /// `MultiPlayerGameMode.setLocalMode(mode)` → `GameType.updatePlayerAbilities`
    /// (login, respawn and `ClientboundGameEventPacket.CHANGE_GAME_MODE`).
    pub fn set_game_mode(&mut self, mode: GameMode) {
        self.game_mode = mode;
        let a = &mut self.abilities;
        match mode {
            GameMode::Creative => {
                a.mayfly = true;
                a.instabuild = true;
                a.invulnerable = true;
            }
            GameMode::Spectator => {
                a.mayfly = true;
                a.instabuild = false;
                a.invulnerable = true;
                a.flying = true;
            }
            _ => {
                a.mayfly = false;
                a.instabuild = false;
                a.invulnerable = false;
                a.flying = false;
            }
        }
        a.may_build = mode != GameMode::Adventure && mode != GameMode::Spectator;
    }

    /// `ClientboundPlayerInfoUpdatePacket` `UPDATE_GAME_MODE` for the player's own entry:
    /// `LocalPlayer.onGameModeChanged` (when it differs) and `PlayerInfo.setGameMode`.
    /// This is what `Player.isSpectator()` / `isCreative()` read.
    pub fn handle_player_info_game_mode(&mut self, mode: GameMode) {
        if self.info_game_mode != mode && mode == GameMode::Spectator {
            self.set_delta_movement(Vec3::new(self.delta_movement.x, 0.0, self.delta_movement.z));
        }
        self.info_game_mode = mode;
    }

    /// Convenience: player info update followed by the local mode change, as on a normal
    /// game mode switch.
    pub fn set_game_mode_both(&mut self, mode: GameMode) {
        self.handle_player_info_game_mode(mode);
        self.set_game_mode(mode);
    }

    /// `Entity.snapTo(x, y, z, yRot, xRot)`: place the player (spawn / test setup).
    pub fn snap_to(&mut self, x: f64, y: f64, z: f64, y_rot: f32, x_rot: f32) {
        self.set_pos_raw(x, y, z);
        self.set_y_rot(y_rot);
        self.set_x_rot(x_rot);
        self.set_old_pos_and_rot();
        self.reapply_position();
    }

    /// `handleUpdateAttributes` for one attribute snapshot (unknown attributes are ignored by
    /// the caller).
    pub fn handle_update_attribute(&mut self, attribute: Attribute, base: f64, modifiers: &[Modifier]) {
        self.attributes.apply_snapshot(attribute, base, modifiers);
    }

    /// `handleUpdateMobEffect` → `forceAddEffect` (only presence and amplifier matter client side).
    pub fn handle_update_mob_effect(&mut self, effect: Effect, amplifier: i32) {
        self.effects[effect as usize] = Some(amplifier);
    }

    /// `handleRemoveMobEffect`
    pub fn handle_remove_mob_effect(&mut self, effect: Effect) {
        self.effects[effect as usize] = None;
    }

    /// `ClientboundSetHealthPacket` → `hurtTo(health)` / food level.
    pub fn handle_set_health(&mut self, health: f32, food_level: i32) {
        self.health = health;
        self.food_level = food_level;
        if health > 0.0 {
            self.death_time = 0;
        }
    }

    /// Entity data update of `DATA_SHARED_FLAGS_ID` for the local player (`assignValues`):
    /// the server's view of on-fire/crouching/sprinting/swimming/invisible/glowing/fall-flying.
    pub fn handle_shared_flags(&mut self, flags: u8) {
        self.shared_flags = flags;
    }

    /// Entity data update of `DATA_POSE`.
    pub fn handle_pose(&mut self, pose: Pose) {
        self.set_pose(pose);
    }

    /// Entity data update of `DATA_NO_GRAVITY`.
    pub fn handle_no_gravity(&mut self, no_gravity: bool) {
        self.no_gravity = no_gravity;
    }

    /// Entity data update of `DATA_LIVING_ENTITY_FLAGS` (bit 0 using item, bit 2 spin attack).
    /// Item use start/stop driven by this flag must be relayed through
    /// [`LocalPlayer::start_using_item`] / [`LocalPlayer::stop_using_item`] by the caller, which
    /// knows the item's `USE_EFFECTS`.
    pub fn handle_living_entity_flags(&mut self, flags: u8) {
        self.auto_spin_attack = flags & 4 != 0;
        if flags & 1 == 0 && self.started_using_item {
            self.stop_using_item();
        }
    }

    /// Entity data update of `SLEEPING_POS_ID` (`setPosToBed` when present).
    pub fn handle_sleeping_pos(&mut self, pos: Option<BlockPos>) {
        self.sleeping_pos = pos;
        if let Some(bed) = pos {
            self.set_pos(bed.x as f64 + 0.5, bed.y as f64 + 0.6875, bed.z as f64 + 0.5);
        }
    }

    /// `Player.stopSleepInBed(false, false)` → `LivingEntity.stopSleeping()` for the local player
    /// (`ClientPacketListener.handleAnimate`, wake up). Returns the bed position when the player was
    /// sleeping in a loaded chunk (`getSleepingPos().filter(level::hasChunkAt)`): the caller sets
    /// that bed's `OCCUPIED` to false on the client level. SEAM: the stand-up position and look
    /// direction (`AbstractBedBlock.findStandUpPosition`) are not computed; a vanilla server
    /// follows the wake-up with a teleport in the same tick that sets both. Then
    /// `setPose(STANDING)`, `setPos(position)` and `clearSleepingPos()`; `sleepCounter` is
    /// server-side state.
    pub fn stop_sleeping<W: World>(&mut self, w: &W) -> Option<BlockPos> {
        let bed = self.sleeping_pos.filter(|p| w.has_chunk_at(p.x, p.z));
        let p = self.position;
        self.set_pose(Pose::Standing);
        self.set_pos(p.x, p.y, p.z);
        self.sleeping_pos = None;
        bed
    }

    /// `Player.startAutoSpinAttack(ticks, ...)` (riptide, driven by item use). On the client only
    /// the ticks are set: the living-entity flag 4 (`isAutoSpinAttack`) comes from the server.
    pub fn start_auto_spin_attack(&mut self, ticks: i32) {
        self.auto_spin_attack_ticks = ticks;
    }

    /// The attacker-side effect of `Player.causeExtraKnockback` when `knockbackAmount > 0`
    /// (a hit that lands while sprinting at full attack strength, or with attack knockback):
    /// `setDeltaMovement(getDeltaMovement().multiply(0.6, 1.0, 0.6)); setSprinting(false);`.
    /// Deciding whether an attack qualifies (attack strength, damage, target) is combat logic
    /// outside the movement sim.
    pub fn apply_attack_knockback_slowdown(&mut self) {
        self.set_delta_movement(self.delta_movement.multiply(0.6, 1.0, 0.6));
        self.set_sprinting(false);
    }

    /// `Player.canCriticalAttack(entity)` for a living target (movement-state part).
    pub fn can_critical_attack<W: World>(&mut self, w: &W) -> bool {
        self.fall_distance > 0.0
            && !self.on_ground
            && !self.on_climbable(w)
            && !self.is_in_water()
            && !self.is_mobility_restricted()
            && !self.is_passenger()
            && !self.is_sprinting()
    }

    /// `ClientPacketListener.handleRespawn`: builds the replacement player the way the
    /// client does. `keep_entity_data` is `packet.shouldKeep(2)`, `keep_attribute_modifiers`
    /// is `packet.shouldKeep(1)`. The caller must then deliver the teleport that follows.
    pub fn respawn<W: World>(&self, w: &W, keep_entity_data: bool, keep_attribute_modifiers: bool, mode: GameMode) -> LocalPlayer {
        let mut p = LocalPlayer::new(self.ver);
        p.options = self.options;
        p.jvm_math = self.jvm_math;
        p.keys = self.keys;
        p.controlled_camera = self.controlled_camera;
        p.food_level = self.food_level;
        p.can_glide_equipment = self.can_glide_equipment;
        p.leather_boots = self.leather_boots;
        if keep_entity_data {
            // createPlayer(level, stats, recipeBook, oldPlayer.getLastSentInput(), oldPlayer.isSprinting())
            p.last_sent_input = self.last_sent_input;
            p.was_sprinting = self.is_sprinting();
            // entityData.assignValues(nonDefaultValues)
            p.shared_flags = self.shared_flags;
            p.no_gravity = self.no_gravity;
            p.auto_spin_attack = self.auto_spin_attack;
            p.health = self.health;
            p.sleeping_pos = self.sleeping_pos;
            if p.pose != self.pose {
                p.set_pose(self.pose);
            }
            p.set_delta_movement(self.delta_movement);
            p.set_y_rot(self.y_rot);
            p.set_x_rot(self.x_rot);
        } else {
            p.last_sent_input = Input::EMPTY;
            p.was_sprinting = false;
            // resetPos()
            p.set_pose(Pose::Standing);
            let mut test_y = p.position.y;
            while test_y > w.min_y() as f64 && test_y <= w.max_y() as f64 {
                p.set_pos(p.position.x, test_y, p.position.z);
                let bb = p.bb;
                if p.no_collision(w, &bb) {
                    break;
                }
                test_y += 1.0;
            }
            p.set_delta_movement(Vec3::ZERO);
            p.set_x_rot(0.0);
            p.health = 20.0;
            p.death_time = 0;
            p.set_y_rot(-180.0);
        }
        if keep_attribute_modifiers {
            p.attributes.assign_all_values(&self.attributes);
        } else {
            p.attributes.assign_base_values(&self.attributes);
        }
        // client is not "loaded" until the level is ready (setClientLoaded(false))
        p.client_loaded = false;
        // gameMode.adjustPlayer(newPlayer); gameMode.setLocalMode(gameType, previousGameType)
        p.abilities = Abilities::default();
        p.info_game_mode = self.info_game_mode;
        p.set_game_mode(mode);
        p
    }
}
