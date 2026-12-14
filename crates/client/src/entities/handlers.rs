//! `ClientPacketListener.handle*` for the packets that are about entities.

use super::entity::{data_id, pose, Entity, H};
use super::kinds::Kind;
use super::world::EntityWorld;
use super::{Ctx, PlayerInfo, State, Team};
use crate::simworld::{SimWorld, StateTable};
use golem_math::{mth, Vec3};
use golem_proto::cb::entity_data::EntityData;
use golem_proto::cb::{self, CbPlayPacket as CP};
use golem_proto::types::unpack_degrees;
use golem_sim::player::calculate_absolute;
use golem_sim::vehicle::BoatStatus;
use golem_sim::{Out, Relative, TeleportChange};

pub(super) fn handle_global(_st: &mut State, _p: &CP) -> bool {
    false
}

fn v3(v: &golem_proto::types::Vec3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

/// `VecDeltaCodec.encode`
fn encode(input: f64) -> i64 {
    golem_math::java::round(input * 4096.0)
}

/// `VecDeltaCodec.decode(xa, ya, za)` against `base`.
fn codec_decode(base: Vec3, xa: i64, ya: i64, za: i64) -> Vec3 {
    if xa == 0 && ya == 0 && za == 0 {
        return base;
    }
    let x = if xa == 0 { base.x } else { (encode(base.x) + xa) as f64 / 4096.0 };
    let y = if ya == 0 { base.y } else { (encode(base.y) + ya) as f64 / 4096.0 };
    let z = if za == 0 { base.z } else { (encode(base.z) + za) as f64 / 4096.0 };
    Vec3::new(x, y, z)
}

impl State {
    /// A `World` for collision queries made on behalf of entity `source`.
    pub(crate) fn world<'a>(&'a self, cx: &Ctx<'a>, source: Option<H>) -> EntityWorld<'a> {
        EntityWorld { base: SimWorld { level: cx.level, table: StateTable::get(cx.v), border: cx.border, block_shapes: Some(cx.block_shapes) }, st: self, source }
    }

    /// `isAlwaysTicking()`
    pub(crate) fn always_ticking(e: &Entity) -> bool {
        matches!(e.kind, Kind::LocalPlayer | Kind::RemotePlayer)
    }

    /// `Entity.setPos(x, y, z)`: `setPosRaw` + `setBoundingBox(makeBoundingBox())`.
    pub(crate) fn set_pos(&mut self, cx: &mut Ctx, h: H, p: Vec3) {
        if Some(h) == self.player {
            cx.player.set_pos(p.x, p.y, p.z);
            self.sync_player(cx);
            return;
        }
        if self.store.e(h).info.is("BlockAttachedEntity") {
            self.block_attached_set_pos(cx, h, p);
            return;
        }
        // class overrides (entities::remote): Shulker, ...
        if super::remote::set_pos(self, cx, h, p) {
            return;
        }
        let always = Self::always_ticking(self.store.e(h));
        self.store.set_pos_raw(h, p.x, p.y, p.z, always);
        let e = self.store.e_mut(h);
        e.bb = e.make_bounding_box_at(e.position);
    }

    /// `Entity.snapTo(x, y, z, yRot, xRot)`
    pub(crate) fn snap_to(&mut self, cx: &mut Ctx, h: H, p: Vec3, y_rot: f32, x_rot: f32) {
        if Some(h) == self.player {
            cx.player.snap_to(p.x, p.y, p.z, y_rot, x_rot);
            self.sync_player(cx);
            return;
        }
        if self.store.e(h).info.is("Painting") {
            // Painting.snapTo: setPos(x, y, z)
            self.block_attached_set_pos(cx, h, p);
            return;
        }
        let always = Self::always_ticking(self.store.e(h));
        self.store.set_pos_raw(h, p.x, p.y, p.z, always);
        let e = self.store.e_mut(h);
        e.set_y_rot(y_rot);
        e.set_x_rot(x_rot);
        e.set_old_pos_and_rot();
        // reapplyPosition(): setPos(position) (BlockAttachedEntity: its own setPos)
        if e.info.is("BlockAttachedEntity") {
            let p = e.position;
            self.block_attached_set_pos(cx, h, p);
            return;
        }
        let p = e.position;
        if super::remote::set_pos(self, cx, h, p) {
            return;
        }
        let e = self.store.e_mut(h);
        e.bb = e.make_bounding_box_at(e.position);
    }

    /// `Entity.absSnapTo(x, y, z, yRot, xRot)`
    pub(crate) fn abs_snap_to(&mut self, cx: &mut Ctx, h: H, p: Vec3, y_rot: f32, x_rot: f32) {
        let cx_ = mth::clamp(p.x, -3.0E7, 3.0E7);
        let cz = mth::clamp(p.z, -3.0E7, 3.0E7);
        {
            let e = self.store.e_mut(h);
            e.xo = cx_;
            e.yo = p.y;
            e.zo = cz;
        }
        self.set_pos(cx, h, Vec3::new(cx_, p.y, cz));
        let e = self.store.e_mut(h);
        // absSnapRotationTo
        e.set_y_rot(y_rot % 360.0f32);
        e.set_x_rot(mth::clampf(x_rot, -90.0, 90.0) % 360.0f32);
        e.y_rot_o = e.y_rot;
        e.x_rot_o = e.x_rot;
    }

    /// `Entity.refreshDimensions()` (client side: no fudging).
    pub(crate) fn refresh_dimensions(&mut self, h: H) {
        let e = self.store.e_mut(h);
        // BlockAttachedEntity.refreshDimensions() is empty: the box is the hanging box
        if e.info.is("BlockAttachedEntity") {
            return;
        }
        e.dimensions = e.get_dimensions(e.pose());
        // reapplyPosition()
        e.bb = e.make_bounding_box_at(e.position);
        // a vehicle the client simulates keeps its size in its body
        let d = e.dimensions;
        if let Some(body) = &mut e.body {
            body.set_body_dimensions(d);
        }
    }

    /// `Entity.moveOrInterpolateTo(position, yRot, xRot)`
    pub(crate) fn move_or_interpolate_to(&mut self, cx: &mut Ctx, h: H, position: Option<Vec3>, y_rot: Option<f32>, x_rot: Option<f32>) {
        self.move_or_interpolate_to_path(cx, h, position, None, y_rot, x_rot);
    }

    /// `Entity.moveOrInterpolateTo(PositionPath, yRot, xRot)`: `path` holds a 26.3 stepped
    /// path's `(position, tickOffset)` steps (only a stepped handler follows them).
    pub(crate) fn move_or_interpolate_to_path(&mut self, cx: &mut Ctx, h: H, position: Option<Vec3>, path: Option<&[(Vec3, i32)]>, y_rot: Option<f32>, x_rot: Option<f32>) {
        let e = self.store.e_mut(h);
        if e.interpolation.is_some() {
            let p = position.unwrap_or_else(|| e.interpolation_position());
            let yr = y_rot.unwrap_or_else(|| e.interpolation_y_rot());
            let xr = x_rot.unwrap_or_else(|| e.interpolation_x_rot());
            if !e.interpolate_to_path(p, path, yr, xr) {
                // interpolationSteps == 0: entity.snapTo(position, yRot, xRot); cancel()
                self.snap_to(cx, h, p, yr, xr);
                if let Some(i) = &mut self.store.e_mut(h).interpolation {
                    i.cancel();
                }
            }
        } else {
            if let Some(p) = position {
                self.set_pos(cx, h, p);
            }
            let e = self.store.e_mut(h);
            if let Some(y) = y_rot {
                e.set_y_rot(y % 360.0f32);
            }
            if let Some(x) = x_rot {
                e.set_x_rot(x % 360.0f32);
            }
        }
    }

    /// `Entity.getControllingPassenger()`
    pub(crate) fn controlling_passenger(&self, h: H) -> Option<H> {
        let e = self.store.get(h)?;
        let first = *e.passengers.first()?;
        let p = self.store.get(first)?;
        match e.kind {
            // AbstractBoat: the first passenger when it is a LivingEntity (26.3: a Player)
            Kind::Boat if self.v_26_3 => matches!(p.kind, Kind::LocalPlayer | Kind::RemotePlayer).then_some(first),
            Kind::Boat => p.info.living.then_some(first),
            // AbstractHorse: isSaddled() && getFirstPassenger() instanceof Player (Mob's own rule,
            // a mob passenger that controls its vehicle, is never local-authoritative)
            _ if e.info.is("AbstractHorse") => (e.saddled && matches!(p.kind, Kind::LocalPlayer | Kind::RemotePlayer)).then_some(first),
            // Pig: isSaddled() && first passenger is a Player holding a carrot on a stick (only
            // the local player's hands are known)
            _ if e.info.is("Pig") => (e.saddled && Some(first) == self.player && self.holding_sticks[0]).then_some(first),
            // Strider: the same with a warped fungus on a stick
            _ if e.info.is("Strider") => (e.saddled && Some(first) == self.player && self.holding_sticks[1]).then_some(first),
            // HappyGhast: isWearingBodyArmor() && !isOnStillTimeout() && getFirstPassenger() instanceof
            // Player (isOnStillTimeout on the client: staysStill(), the server's timeout is not synced)
            _ if e.info.is("HappyGhast") => {
                let harnessed = !e.item_by_slot(super::equipment::slot::BODY).is_empty();
                let still = e.info.acc("HappyGhast", "STAYS_STILL").is_some_and(|a| e.data_bool(a));
                (harnessed && !still && matches!(p.kind, Kind::LocalPlayer | Kind::RemotePlayer)).then_some(first)
            }
            _ => None,
        }
    }

    /// `Entity.isLocalInstanceAuthoritative()` on the client.
    pub(crate) fn is_local_instance_authoritative(&self, h: H) -> bool {
        if Some(h) == self.player {
            return true;
        }
        let Some(e) = self.store.get(h) else { return false };
        if e.kind == Kind::RemotePlayer {
            return false;
        }
        match self.controlling_passenger(h) {
            Some(p) => self.is_local_instance_authoritative(p),
            None => false,
        }
    }

    /// `Entity.getKnownMovement()`: a vehicle a player controls reports its controller's
    /// movement (a player's own is its delta movement).
    pub(crate) fn known_movement(&self, cx: &Ctx, h: H) -> Vec3 {
        let e = self.store.e(h);
        if let Some(c) = self.controlling_passenger(h) {
            if e.is_alive() {
                if Some(c) == self.player {
                    return cx.player.get_delta_movement();
                }
                let ce = self.store.e(c);
                if ce.kind == Kind::RemotePlayer {
                    return ce.delta_movement;
                }
            }
        }
        if Some(h) == self.player {
            return cx.player.get_delta_movement();
        }
        e.delta_movement
    }

    /// `Entity.countPlayerPassengers()`: players among the indirect passengers.
    pub(crate) fn count_player_passengers(&self, h: H) -> usize {
        let Some(e) = self.store.get(h) else { return 0 };
        e.passengers
            .iter()
            .map(|&p| {
                let own = self.store.get(p).map(|p| matches!(p.kind, Kind::LocalPlayer | Kind::RemotePlayer) as usize).unwrap_or(0);
                own + self.count_player_passengers(p)
            })
            .sum()
    }

    /// `Entity.hasIndirectPassenger(entity)`
    pub(crate) fn has_indirect_passenger(&self, vehicle: H, entity: H) -> bool {
        let Some(mut ridden) = self.store.get(entity).and_then(|e| e.vehicle) else { return false };
        loop {
            if ridden == vehicle {
                return true;
            }
            match self.store.get(ridden).and_then(|e| e.vehicle) {
                Some(next) => ridden = next,
                None => return false,
            }
        }
    }

    /// `Entity.getRootVehicle()`
    pub(crate) fn root_vehicle(&self, mut h: H) -> H {
        while let Some(v) = self.store.get(h).and_then(|e| e.vehicle) {
            h = v;
        }
        h
    }

    /// `Entity.removeVehicle()` / `stopRiding()`
    pub(crate) fn stop_riding(&mut self, cx: &mut Ctx, h: H) {
        let Some(old) = self.store.get_mut(h).and_then(|e| e.vehicle.take()) else { return };
        if let Some(v) = self.store.get_mut(old) {
            v.passengers.retain(|p| *p != h);
        }
        self.store.e_mut(h).boarding_cooldown = 60;
        if Some(h) == self.player {
            cx.player.set_vehicle(None);
        }
    }

    /// Recompute what the simulated player knows about its vehicle (see `golem_sim::VehicleState`).
    pub(crate) fn refresh_vehicle_state(&mut self, cx: &mut Ctx) {
        let Some(pl) = self.player else { return };
        let Some(v) = self.store.get(pl).and_then(|e| e.vehicle) else {
            if cx.player.vehicle.is_some() {
                cx.player.set_vehicle(None);
            }
            return;
        };
        let root = self.root_vehicle(pl);
        let authoritative = self.is_local_instance_authoritative(root);
        let r = self.store.e(root);
        // ServerboundMoveVehiclePacket.fromEntity: an interpolating vehicle reports its target
        let (p, y_rot, x_rot) = if r.is_interpolating() { (r.interpolation_position(), r.interpolation_y_rot(), r.interpolation_x_rot()) } else { (r.position, r.y_rot, r.x_rot) };
        let on_ground = r.on_ground;
        let ve = self.store.e(v);
        let controlled = self.controlling_passenger(v) == Some(pl);
        let state = golem_sim::VehicleState {
            id: ve.id,
            authoritative,
            x: p.x,
            y: p.y,
            z: p.z,
            y_rot,
            x_rot,
            on_ground,
            can_sprint: self.can_sprint(v),
            jump_cooldown: if controlled { self.jump_cooldown(v) } else { None },
            controls_boat: controlled && ve.kind == Kind::Boat,
            boat_y_rot: (ve.kind == Kind::Boat).then_some(ve.y_rot),
            // AbstractBoat.modifyPassengerFluidInteractionBox: unchanged when isUnderWater()
            boat_fluid_clip: (ve.kind == Kind::Boat
                && !matches!(ve.boat.status, Some(BoatStatus::UnderWater | BoatStatus::UnderFlowingWater)))
            .then_some(ve.bb.max_y),
        };
        cx.player.set_vehicle(Some(state));
    }

    /// `Entity.canSprint()`
    pub(crate) fn can_sprint(&self, h: H) -> bool {
        // Entity.canSprint(): false; Camel: true
        self.store.get(h).is_some_and(|e| e.info.is("Camel"))
    }

    /// `Camel.isCamelSitting()`: `LAST_POSE_CHANGE_TICK < 0`
    pub(crate) fn camel_sitting(e: &Entity) -> bool {
        e.info.acc("Camel", "LAST_POSE_CHANGE_TICK").is_some_and(|id| e.data_long(id, 0) < 0)
    }

    /// `Camel.getPoseTime()`: `gameTime - |LAST_POSE_CHANGE_TICK|`
    pub(crate) fn camel_pose_time(&self, e: &Entity) -> i64 {
        let last = e.info.acc("Camel", "LAST_POSE_CHANGE_TICK").map(|id| e.data_long(id, 0)).unwrap_or(0);
        self.game_time.wrapping_sub(last.wrapping_abs())
    }

    /// `Camel.isInPoseTransition()`
    pub(crate) fn camel_in_pose_transition(&self, e: &Entity) -> bool {
        self.camel_pose_time(e) < if Self::camel_sitting(e) { 40 } else { 52 }
    }

    /// `Camel.refuseToMove()`
    pub(crate) fn camel_refuse_to_move(&self, e: &Entity) -> bool {
        Self::camel_sitting(e) || self.camel_in_pose_transition(e)
    }

    /// `PlayerRideableJumping.canJump()` → `Some(getJumpCooldown())`
    pub(crate) fn jump_cooldown(&self, h: H) -> Option<i32> {
        let e = self.store.get(h)?;
        if e.info.is("Camel") {
            // Camel.canJump(): !refuseToMove() && super.canJump(); getJumpCooldown(): dashCooldown
            return (e.saddled && !self.camel_refuse_to_move(e)).then_some(e.horse.dash_cooldown);
        }
        // AbstractHorse.canJump(): isSaddled(); getJumpCooldown(): 0
        (is_simulated_horse(e) && e.saddled).then_some(0)
    }

    /// `Entity.ejectPassengers()`
    pub(crate) fn eject_passengers(&mut self, cx: &mut Ctx, h: H) {
        let passengers: Vec<H> = self.store.get(h).map(|e| e.passengers.clone()).unwrap_or_default();
        for p in passengers.into_iter().rev() {
            self.stop_riding(cx, p);
        }
    }

    /// `ClientLevel.removeEntity(id, reason)` → `entity.setRemoved(reason)` → `Callback.onRemove`.
    pub(crate) fn remove_entity(&mut self, cx: &mut Ctx, h: H) {
        let Some(e) = self.store.get_mut(h) else { return };
        e.removed = true;
        // setRemoved: shouldDestroy -> stopRiding(); passengers.forEach(stopRiding)
        self.stop_riding(cx, h);
        let passengers: Vec<H> = self.store.e(h).passengers.clone();
        for p in passengers {
            self.stop_riding(cx, p);
        }
        // onTrackingEnd: entity.unRide() (already unlinked)
        let always = Self::always_ticking(self.store.e(h));
        self.store.remove(h, always);
        if self.player == Some(h) {
            self.player = None;
        }
    }

    /// `Entity.startRiding(vehicle, force = true, sendEventAndTriggers = false)`
    fn start_riding(&mut self, cx: &mut Ctx, h: H, vehicle: H) -> bool {
        if self.store.e(h).vehicle == Some(vehicle) {
            return false;
        }
        // for (vehicleEntity = entityToRide; vehicleEntity.vehicle != null; ...) if (vehicleEntity.vehicle == this) return false
        let mut ve = vehicle;
        while let Some(next) = self.store.get(ve).and_then(|e| e.vehicle) {
            if next == h {
                return false;
            }
            ve = next;
        }
        if self.store.e(h).is_passenger() {
            self.stop_riding(cx, h);
        }
        // setPose(Pose.STANDING)
        self.set_pose(cx, h, pose::STANDING);
        self.store.e_mut(h).vehicle = Some(vehicle);
        // addPassenger: appended on the client
        self.store.e_mut(vehicle).passengers.push(h);
        let v = self.store.e(vehicle);
        if v.info.is("AbstractHorse") {
            // AbstractHorse.addPassenger: passenger.absSnapRotationTo(getViewYRot(0.0F), getViewXRot(0.0F))
            // (LivingEntity.getViewYRot(0) = yHeadRotO, Entity.getViewXRot(0) = xRotO)
            let (y_rot, x_rot) = (v.y_head_rot_o, mth::lerpf(0.0, v.x_rot_o, v.x_rot));
            if Some(h) == self.player {
                cx.player.abs_snap_rotation_to(y_rot, x_rot);
            } else {
                let p = self.store.e_mut(h);
                p.set_y_rot(y_rot % 360.0f32);
                p.set_x_rot(mth::clampf(x_rot, -90.0, 90.0) % 360.0f32);
                p.y_rot_o = p.y_rot;
                p.x_rot_o = p.x_rot;
            }
        }
        if Some(h) == self.player {
            self.refresh_vehicle_state(cx);
        }
        true
    }

    /// `Entity.setPose(pose)`: `entityData.set(DATA_POSE, pose)` with its change notification.
    pub(crate) fn set_pose(&mut self, cx: &mut Ctx, h: H, p: i32) {
        if Some(h) == self.player {
            if let Some(sp) = sim_pose(p) {
                if cx.player.pose() != sp {
                    cx.player.handle_pose(sp);
                }
            }
            return;
        }
        let e = self.store.e_mut(h);
        if e.pose() != p {
            set_data(e, data_id::POSE, EntityData::Pose(p));
            self.on_synced_data_updated(cx, h, data_id::POSE);
        }
    }

    /// `Entity.onSyncedDataUpdated(accessor)` for a remote entity.
    fn on_synced_data_updated(&mut self, cx: &mut Ctx, h: H, id: u8) {
        let e = self.store.e(h);
        let (living, ageable) = (e.info.living, e.info.ageable);
        // AgeableMob
        if ageable && id == data_id::AGEABLE_BABY {
            self.refresh_dimensions(h);
        }
        // LivingEntity
        if living && id == data_id::SLEEPING_POS {
            if let Some(bed) = self.store.e(h).sleeping_pos() {
                // setPosToBed
                self.set_pos(cx, h, Vec3::new(bed.x as f64 + 0.5, bed.y as f64 + 0.6875, bed.z as f64 + 0.5));
            }
        }
        // HangingEntity: DATA_DIRECTION -> setDirection(getDirection()); ItemFrame: DATA_ITEM and
        // Painting: DATA_PAINTING_VARIANT_ID -> recalculateBoundingBox()
        let e = self.store.e(h);
        if e.info.is("HangingEntity") {
            if e.info.acc("HangingEntity", "DATA_DIRECTION") == Some(id) {
                if let Some(EntityData::Direction(d)) = e.data(id) {
                    let d = golem_math::Direction::VALUES[*d as usize];
                    self.hanging_set_direction(cx, h, d);
                }
            } else if e.info.acc("ItemFrame", "DATA_ITEM") == Some(id) || e.info.acc("Painting", "DATA_PAINTING_VARIANT_ID") == Some(id) {
                self.recalculate_bounding_box(cx, h);
            }
        }
        // Entity
        if id == data_id::POSE {
            self.refresh_dimensions(h);
        }
        // class-specific onSyncedDataUpdated (entities::remote)
        super::remote::on_synced_data_updated(self, cx, h, id);
        // Pig / Strider.onSyncedDataUpdated: DATA_BOOST_TIME -> steering.onSynced()
        let e = self.store.e(h);
        let boost = e.info.acc("Pig", "DATA_BOOST_TIME").or_else(|| e.info.acc("Strider", "DATA_BOOST_TIME"));
        if boost == Some(id) {
            self.store.e_mut(h).steering.on_synced();
        }
        // Camel.onSyncedDataUpdated: !firstTick && DASH -> dashCooldown = dashCooldown == 0 ? 55 : dashCooldown
        let e = self.store.e(h);
        if e.info.acc("Camel", "DASH") == Some(id) && !e.first_tick {
            let e = self.store.e_mut(h);
            if e.horse.dash_cooldown == 0 {
                e.horse.dash_cooldown = 55;
            }
        }
    }
}

fn set_data(e: &mut Entity, id: u8, value: EntityData) {
    e.set_data(id, value);
}

/// Map a `Pose` ordinal to the simulation's player pose.
fn sim_pose(p: i32) -> Option<golem_sim::Pose> {
    use golem_sim::Pose as P;
    Some(match p {
        pose::STANDING => P::Standing,
        pose::FALL_FLYING => P::FallFlying,
        pose::SLEEPING => P::Sleeping,
        pose::SWIMMING => P::Swimming,
        pose::SPIN_ATTACK => P::SpinAttack,
        pose::CROUCHING => P::Crouching,
        pose::DYING => P::Dying,
        _ => return None,
    })
}

/// The mob effects the simulation tracks, by registry path.
fn sim_effect(v: golem::version::Version, id: i32) -> Option<golem_sim::Effect> {
    use golem_sim::Effect as E;
    let name = golem::data::get(v).registry_name("mob_effect", id as u32)?;
    Some(match name.strip_prefix("minecraft:").unwrap_or(name) {
        "jump_boost" => E::JumpBoost,
        "slow_falling" => E::SlowFalling,
        "levitation" => E::Levitation,
        "dolphins_grace" => E::DolphinsGrace,
        "blindness" => E::Blindness,
        "weaving" => E::Weaving,
        _ => return None,
    })
}

/// `setValuesFromPositionPacket(change, relatives, entity, interpolate)` for a remote entity.
fn set_values_from_position_packet(st: &mut State, cx: &mut Ctx, h: H, change: TeleportChange, relatives: Relative, interpolate: bool) -> bool {
    let known_movement = st.known_movement(cx, h);
    let e = st.store.e(h);
    // PositionMoveRotation.of(entity)
    let current = TeleportChange {
        position: e.interpolation_position(),
        delta_movement: known_movement,
        y_rot: e.interpolation_y_rot(),
        x_rot: e.interpolation_x_rot(),
    };
    let new_values = calculate_absolute(current, change, relatives);
    let too_big = current.position.distance_to_sqr(new_values.position) > 4096.0;
    if interpolate && !too_big {
        st.move_or_interpolate_to(cx, h, Some(new_values.position), Some(new_values.y_rot), Some(new_values.x_rot));
        st.store.e_mut(h).delta_movement = new_values.delta_movement;
        true
    } else {
        st.set_pos(cx, h, new_values.position);
        let e = st.store.e_mut(h);
        e.delta_movement = new_values.delta_movement;
        e.set_y_rot(new_values.y_rot);
        e.set_x_rot(new_values.x_rot);
        let current_interpolation = TeleportChange { position: e.old_position(), delta_movement: Vec3::ZERO, y_rot: e.y_rot_o, x_rot: e.x_rot_o };
        let iv = calculate_absolute(current_interpolation, change, relatives);
        e.xo = iv.position.x;
        e.yo = iv.position.y;
        e.zo = iv.position.z;
        e.y_rot_o = iv.y_rot;
        e.x_rot_o = iv.x_rot;
        false
    }
}

/// Run the listener method for one packet. Packets the handler sends are queued on the
/// player's `out` (one ordered stream with what the simulation sends).
pub(super) fn handle(st: &mut State, cx: &mut Ctx, p: &CP) {
    st.sync_player(cx);
    handle_inner(st, cx, p);
    st.sync_player(cx);
}

fn handle_inner(st: &mut State, cx: &mut Ctx, p: &CP) {
    match p {
        CP::AddEntity(p) => handle_add_entity(st, cx, p),
        CP::RemoveEntities(p) => {
            for &id in &p.entity_ids {
                let Some(h) = st.store.by_id(id) else { continue };
                if let Some(pl) = st.player {
                    if st.has_indirect_passenger(h, pl) {
                        st.removed_player_vehicle_id = Some(id);
                    }
                }
                st.remove_entity(cx, h);
            }
        }
        CP::SetEntityMotion(p) => {
            // The local player's own motion is applied by the core handler.
            if let Some(h) = st.store.by_id(p.id) {
                if Some(h) != st.player {
                    st.store.e_mut(h).lerp_motion(v3(&p.movement));
                }
            }
        }
        CP::SetEntityData(p) => handle_set_entity_data(st, cx, p),
        CP::EntityPositionSync(p) => {
            let Some(h) = st.store.by_id(p.id) else { return };
            let pos = v3(&p.position);
            st.store.e_mut(h).codec_base = pos;
            if !st.is_local_instance_authoritative(h) {
                let too_big = st.store.e(h).position.distance_to_sqr(pos) > 4096.0;
                if st.store.is_ticking(h) && !too_big {
                    // 26.3: moveOrInterpolateTo(positionPath, yRot, xRot)
                    let path: Option<Vec<(Vec3, i32)>> =
                        p.steps.as_ref().filter(|s| !s.is_empty()).map(|s| s.iter().map(|s| (v3(&s.position), s.tick_offset)).collect());
                    st.move_or_interpolate_to_path(cx, h, Some(pos), path.as_deref(), Some(p.y_rot), Some(p.x_rot));
                } else {
                    st.snap_to(cx, h, pos, p.y_rot, p.x_rot);
                }
                if let Some(pl) = st.player {
                    if !st.store.e(h).is_interpolating() && st.has_indirect_passenger(h, pl) {
                        st.position_rider(cx, h, pl);
                        cx.player.set_old_pos_and_rot();
                    }
                }
                st.set_on_ground(cx, h, p.on_ground);
            }
        }
        CP::TeleportEntity(p) => {
            let change = TeleportChange { position: v3(&p.change.position), delta_movement: v3(&p.change.delta_movement), y_rot: p.change.y_rot, x_rot: p.change.x_rot };
            let relatives = Relative(p.relatives as u32);
            match st.store.by_id(p.id) {
                None => {
                    if st.removed_player_vehicle_id == Some(p.id) {
                        // setValuesFromPositionPacket(change, relatives, player, false)
                        cx.player.set_values_from_position_packet(change, relatives);
                        let pos = cx.player.position();
                        let (y_rot, x_rot) = (cx.player.get_y_rot(), cx.player.get_x_rot());
                        cx.player.out.push(Out::MovePosRot { x: pos.x, y: pos.y, z: pos.z, y_rot, x_rot, on_ground: false, horizontal_collision: false });
                    }
                }
                Some(h) if Some(h) == st.player => {
                    // A teleport_entity addressed to the local player itself: vanilla servers never
                    // send it (the player is moved with player_position).
                }
                Some(h) => {
                    let has_relative = relatives.contains(Relative::X) || relatives.contains(Relative::Y) || relatives.contains(Relative::Z);
                    let authoritative = st.is_local_instance_authoritative(h);
                    let interpolate = st.store.is_ticking(h) || !authoritative || has_relative;
                    let was_interpolated = set_values_from_position_packet(st, cx, h, change, relatives, interpolate);
                    st.set_on_ground(cx, h, p.on_ground);
                    if let Some(pl) = st.player {
                        if !was_interpolated && st.has_indirect_passenger(h, pl) {
                            st.position_rider(cx, h, pl);
                            cx.player.set_old_pos_and_rot();
                            if authoritative {
                                let o = st.move_vehicle_out(h);
                                cx.player.out.push(o);
                            }
                        }
                    }
                }
            }
        }
        CP::MoveEntityPos(p) => handle_move_entity(st, cx, p.entity_id, Some(&p.delta), None, p.on_ground),
        CP::MoveEntityPosRot(p) => handle_move_entity(st, cx, p.entity_id, Some(&p.delta), Some((p.y_rot, p.x_rot)), p.on_ground),
        CP::MoveEntityRot(p) => handle_move_entity(st, cx, p.entity_id, None, Some((p.y_rot, p.x_rot)), p.on_ground),
        CP::RotateHead(p) => {
            if let Some(h) = st.store.by_id(p.entity_id) {
                if Some(h) != st.player {
                    st.store.e_mut(h).lerp_head_to(unpack_degrees(p.y_head_rot), 3);
                }
            }
        }
        CP::SetPassengers(p) => handle_set_passengers(st, cx, p),
        CP::MoveVehicle(p) => handle_move_vehicle(st, cx, p),
        // handleSetTime: level.setTimeFromServer(gameTime)
        CP::SetTime(p) => st.game_time = p.game_time,
        // handleTickingState / handleTickingStep
        CP::TickingState(p) => {
            st.tick_rate.set_tick_rate(p.tick_rate);
            st.tick_rate.is_frozen = p.is_frozen;
        }
        CP::TickingStep(p) => st.tick_rate.frozen_ticks_to_run = p.tick_steps,
        CP::EntityEvent(p) => {
            if let Some(h) = st.store.by_id(p.entity_id) {
                handle_entity_event(st, cx, h, p.event_id);
            }
        }
        CP::UpdateAttributes(p) => {
            // Only what changes an entity's size is kept for remote entities; the local player's
            // attributes are applied by the core handler.
            let Some(h) = st.store.by_id(p.entity_id) else { return };
            if Some(h) == st.player {
                return;
            }
            let data = golem::data::get(cx.v);
            for a in &p.attributes {
                let Some(name) = data.registry_name("attribute", a.attribute as u32) else { continue };
                let Some(attr) = golem_sim::Attribute::from_path(name.strip_prefix("minecraft:").unwrap_or(name)) else { continue };
                let mods: Vec<golem_sim::Modifier> = a
                    .modifiers
                    .iter()
                    .map(|m| golem_sim::Modifier {
                        id: golem_sim::ModifierId::parse(&m.id),
                        amount: m.amount,
                        operation: golem_sim::Operation::from_id(m.operation as i32).unwrap_or(golem_sim::Operation::AddValue),
                    })
                    .collect();
                // AttributeInstance: setBaseValue(base); removeModifiers(); addTransientModifier(each)
                let e = st.store.e_mut(h);
                if let Some(body) = &mut e.body {
                    body.handle_update_attribute(attr, a.base, &mods);
                }
                match e.attribute_snapshots.iter_mut().find(|s| s.0 == attr) {
                    Some(s) => {
                        s.1 = a.base;
                        s.2.clone_from(&mods);
                    }
                    None => e.attribute_snapshots.push((attr, a.base, mods.clone())),
                }
                if attr == golem_sim::Attribute::Scale {
                    let mut inst = golem_sim::attributes::AttributeInstance::new(golem_sim::Attribute::Scale);
                    inst.set_base_value(a.base);
                    for m in mods {
                        inst.add_transient_modifier(m);
                    }
                    e.scale_attribute = Some(inst.value());
                    e.scale_dirty = true;
                }
            }
        }
        CP::UpdateMobEffect(p) => {
            if st.store.by_id(p.entity_id) == st.player && st.player.is_some() {
                if let Some(e) = sim_effect(cx.v, p.effect) {
                    cx.player.handle_update_mob_effect(e, p.amplifier);
                }
            }
        }
        CP::RemoveMobEffect(p) => {
            if st.store.by_id(p.entity_id) == st.player && st.player.is_some() {
                if let Some(e) = sim_effect(cx.v, p.effect) {
                    cx.player.handle_remove_mob_effect(e);
                }
            }
        }
        CP::PlayerInfoUpdate(p) => {
            use cb::player_info_action as act;
            for e in &p.entries {
                if p.actions & act::ADD_PLAYER != 0 {
                    if let Some((name, _)) = &e.profile {
                        // putIfAbsent
                        st.player_infos.entry(e.profile_id).or_insert_with(|| PlayerInfo { name: name.clone(), game_mode: 0 });
                    }
                }
            }
            for e in &p.entries {
                let Some(info) = st.player_infos.get_mut(&e.profile_id) else { continue };
                if p.actions & act::UPDATE_GAME_MODE != 0 {
                    if let Some(mode) = e.game_mode {
                        if e.profile_id == cx.player_uuid {
                            // LocalPlayer.onGameModeChanged + PlayerInfo.setGameMode
                            cx.player.handle_player_info_game_mode(match mode {
                                1 => golem_sim::GameMode::Creative,
                                2 => golem_sim::GameMode::Adventure,
                                3 => golem_sim::GameMode::Spectator,
                                _ => golem_sim::GameMode::Survival,
                            });
                        }
                        info.game_mode = mode;
                    }
                }
            }
            st.refresh_spectators();
        }
        CP::PlayerInfoRemove(p) => {
            for id in &p.profile_ids {
                st.player_infos.remove(id);
            }
            st.refresh_spectators();
        }
        CP::SetPlayerTeam(p) => {
            // method: 0 add, 1 remove, 2 change, 3 join, 4 leave
            if p.method == 0 {
                st.teams.entry(p.name.clone()).or_default();
            } else if !st.teams.contains_key(&p.name) {
                return;
            }
            if let Some(params) = &p.parameters {
                st.teams.insert(p.name.clone(), Team { collision_rule: params.collision_rule });
            }
            if p.method == 0 || p.method == 3 {
                for player in &p.players {
                    st.team_of.insert(player.clone(), p.name.clone());
                }
            } else if p.method == 4 {
                for player in &p.players {
                    if st.team_of.get(player) == Some(&p.name) {
                        st.team_of.remove(player);
                    }
                }
            }
            if p.method == 1 {
                st.teams.remove(&p.name);
                st.team_of.retain(|_, t| *t != p.name);
            }
        }
        CP::SetCamera(p) => {
            if st.store.by_id(p.camera_id).is_some() {
                let own = p.camera_id == cx.player_id;
                st.camera = (!own).then_some(p.camera_id);
                cx.player.controlled_camera = own;
            }
        }
        CP::SetEquipment(p) => st.handle_set_equipment(cx.v, p),
        CP::SetEntityLink(p) => st.handle_entity_link(p),
        CP::LevelChunkWithLight(p) => super::chunk_ticking(st, p.x, p.z, true),
        CP::ForgetLevelChunk(p) => super::chunk_ticking(st, p.pos.x, p.pos.z, false),
        CP::Respawn(p) => {
            // handleRespawn: on a dimension change a new ClientLevel; minecraft.setCameraEntity(null)
            // ...; level.addEntity(newPlayer), which first removes the old player (same id), so
            // the new player is ticked LAST in the same level. The core replaces the simulated
            // player right after this hook; `ensure_player` re-adds the slot at the next sync point.
            st.respawn_changed_dimension = st.dimension.as_deref() != Some(p.spawn_info.dimension.as_str());
            if st.respawn_changed_dimension {
                st.reset_level();
            } else {
                if let Some(old) = st.player.take() {
                    st.remove_entity(cx, old);
                }
                st.camera = None;
            }
            st.dimension = Some(p.spawn_info.dimension.clone());
        }
        _ => {}
    }
}

fn handle_add_entity(st: &mut State, cx: &mut Ctx, p: &cb::AddEntity) {
    if st.removed_player_vehicle_id == Some(p.id) {
        st.removed_player_vehicle_id = None;
    }
    let types = State::types(cx.v);
    let Some(info) = types.info(p.kind) else { return };
    let mut e = Entity::new(p.id, p.uuid, p.kind, info);
    if info.kind == Kind::RemotePlayer {
        // createEntityFromPacket: a player needs its PlayerInfo first
        let Some(pi) = st.player_infos.get(&p.uuid) else { return };
        e.scoreboard_name = pi.name.clone();
    }
    let (x, y, z) = (p.x, p.y, p.z);
    let (y_rot, x_rot) = (unpack_degrees(p.y_rot), unpack_degrees(p.x_rot));
    // recreateFromPacket: the entity is not in the level yet, so position it directly.
    e.codec_base = Vec3::new(x, y, z);
    let place = |e: &mut Entity, x: f64, y: f64, z: f64| {
        e.position = Vec3::new(x, y, z);
        e.block_position = golem_math::BlockPos::new(mth::floor(x), mth::floor(y), mth::floor(z));
        e.bb = e.make_bounding_box_at(e.position);
    };
    if info.living {
        // LivingEntity.recreateFromPacket
        let head = unpack_degrees(p.y_head_rot);
        e.y_body_rot = head;
        e.y_head_rot = head;
        e.y_head_rot_o = head;
        // absSnapTo(x, y, z, yRot, xRot)
        let cxx = mth::clamp(x, -3.0E7, 3.0E7);
        let czz = mth::clamp(z, -3.0E7, 3.0E7);
        e.xo = cxx;
        e.yo = y;
        e.zo = czz;
        place(&mut e, cxx, y, czz);
        e.set_y_rot(y_rot % 360.0f32);
        e.set_x_rot(mth::clampf(x_rot, -90.0, 90.0) % 360.0f32);
        e.y_rot_o = e.y_rot;
        e.x_rot_o = e.x_rot;
    } else {
        // Entity.recreateFromPacket: snapTo(x, y, z, yRot, xRot)
        place(&mut e, x, y, z);
        e.set_y_rot(y_rot);
        e.set_x_rot(x_rot);
        e.set_old_pos_and_rot();
    }
    e.delta_movement = v3(&p.movement);
    // class recreateFromPacket steps (entities::remote)
    super::remote::recreate_from_packet(&mut e);
    // LivingEntity(): setHealth(getMaxHealth()) with the type's default attributes; a server never
    // sends a health equal to the accessor's default (1.0)
    if info.living {
        let max = super::equipment::default_attribute(cx.v, p.kind, "max_health").unwrap_or(20.0) as f32;
        e.set_data(data_id::HEALTH, EntityData::Float(max));
    }
    e.spawn_data = p.data;
    // Projectile.recreateFromPacket: setOwner(level.getEntity(packet.getData())) when known
    if info.is("Projectile") {
        e.owner = st.entity(p.data).map(|o| o.uuid);
    }
    // FallingBlockEntity.recreateFromPacket: blockState = Block.stateById(packet.getData());
    // setPos(x, y, z) (where super.recreateFromPacket already put it)
    if info.is("FallingBlockEntity") {
        e.falling_block_state = p.data as u32;
    }
    // ClientLevel.addEntity: removeEntity(id, DISCARDED), then add
    if let Some(old) = st.store.by_id(p.id) {
        st.remove_entity(cx, old);
    }
    let always = State::always_ticking(&e);
    let h = st.store.add(e, always);
    if info.is("BlockAttachedEntity") {
        // Entity.recreateFromPacket -> snapTo -> setPos: pos = containing(x, y, z);
        // recalculateBoundingBox() (Painting.snapTo is setPos alone)
        st.block_attached_set_pos(cx, h, Vec3::new(x, y, z));
        // ItemFrame / Painting.recreateFromPacket: setDirection(Direction.from3DDataValue(data))
        if info.is("HangingEntity") {
            st.hanging_set_direction(cx, h, golem_math::Direction::from_3d_data_value(p.data));
        }
    }
}

fn handle_move_entity(st: &mut State, cx: &mut Ctx, id: i32, delta: Option<&cb::VecDelta>, rot: Option<(i8, i8)>, on_ground: bool) {
    let Some(h) = st.store.by_id(id) else { return };
    // packet.getPositionDelta().decode(positionCodec).endPosition(): a 26.3 stepped path decodes
    // step by step, each step against the previous one (an axis whose delta is 0 keeps the
    // previous value unrounded); the end point is the last step.
    let end = |base: Vec3| -> Vec3 {
        match delta {
            Some(cb::VecDelta::Linear { xa, ya, za }) => codec_decode(base, *xa as i64, *ya as i64, *za as i64),
            Some(cb::VecDelta::Stepped(steps)) => steps.iter().fold(base, |b, s| codec_decode(b, s.xa as i64, s.ya as i64, s.za as i64)),
            None => base,
        }
    };
    if st.is_local_instance_authoritative(h) {
        if delta.is_some() {
            let e = st.store.e_mut(h);
            e.codec_base = end(e.codec_base);
        }
        return;
    }
    let rot = rot.map(|(y, x)| (unpack_degrees(y), unpack_degrees(x)));
    if delta.is_some() {
        let e = st.store.e_mut(h);
        let base = e.codec_base;
        let pos = end(base);
        e.codec_base = pos;
        // PositionPath.Stepped: the decoded steps with their tick offsets
        let path: Option<Vec<(Vec3, i32)>> = match delta {
            Some(cb::VecDelta::Stepped(steps)) if !steps.is_empty() => {
                let mut b = base;
                Some(steps.iter().map(|s| {
                    b = codec_decode(b, s.xa as i64, s.ya as i64, s.za as i64);
                    (b, s.ticks)
                }).collect())
            }
            _ => None,
        };
        let (y, x) = match rot {
            Some((y, x)) => (Some(y), Some(x)),
            None => (None, None),
        };
        st.move_or_interpolate_to_path(cx, h, Some(pos), path.as_deref(), y, x);
    } else if let Some((y, x)) = rot {
        st.move_or_interpolate_to(cx, h, None, Some(y), Some(x));
    }
    st.set_on_ground(cx, h, on_ground);
}

fn handle_set_entity_data(st: &mut State, cx: &mut Ctx, p: &cb::entity_data::SetEntityData) {
    let Some(h) = st.store.by_id(p.id) else { return };
    if Some(h) == st.player {
        // SynchedEntityData.assignValues on the local player: what the movement simulation reads.
        for item in &p.items {
            match (item.id, &item.value) {
                (data_id::SHARED_FLAGS, EntityData::Byte(b)) => cx.player.handle_shared_flags(*b as u8),
                (data_id::NO_GRAVITY, EntityData::Boolean(b)) => cx.player.handle_no_gravity(*b),
                (data_id::POSE, EntityData::Pose(pz)) => {
                    if let Some(sp) = sim_pose(*pz) {
                        cx.player.handle_pose(sp);
                    }
                }
                (data_id::LIVING_ENTITY_FLAGS, EntityData::Byte(b)) => cx.player.handle_living_entity_flags(*b as u8),
                (data_id::HEALTH, EntityData::Float(f)) => cx.player.handle_health_data(*f),
                (data_id::SLEEPING_POS, EntityData::OptionalBlockPos(pos)) => {
                    cx.player.handle_sleeping_pos(pos.as_ref().map(|b| golem_math::BlockPos::new(b.x, b.y, b.z)));
                }
                _ => {}
            }
        }
        st.sync_player(cx);
        return;
    }
    for item in &p.items {
        set_data(st.store.e_mut(h), item.id, item.value.clone());
        st.on_synced_data_updated(cx, h, item.id);
    }
}

fn handle_set_passengers(st: &mut State, cx: &mut Ctx, p: &cb::SetPassengers) {
    let Some(vehicle) = st.store.by_id(p.vehicle) else { return };
    let player = st.player;
    let was_player_mounted = player.map(|pl| st.has_indirect_passenger(vehicle, pl)).unwrap_or(false);
    st.eject_passengers(cx, vehicle);
    for &id in &p.passengers {
        let Some(passenger) = st.store.by_id(id) else { continue };
        st.start_riding(cx, passenger, vehicle);
        if Some(passenger) == player {
            st.removed_player_vehicle_id = None;
            if !was_player_mounted && st.store.e(vehicle).kind == Kind::Boat {
                let y_rot = st.store.e(vehicle).y_rot;
                cx.player.y_rot_o = y_rot;
                cx.player.set_y_rot(y_rot);
                cx.player.y_head_rot = y_rot;
            }
        }
    }
}

/// `ClientPacketListener.handleMoveVehicle`: the server corrects the vehicle the client simulates.
fn handle_move_vehicle(st: &mut State, cx: &mut Ctx, p: &cb::MoveVehicle) {
    let Some(pl) = st.player else { return };
    let vehicle = st.root_vehicle(pl);
    if vehicle == pl || !st.is_local_instance_authoritative(vehicle) {
        return;
    }
    let target = v3(&p.position);
    // currentTarget: the interpolation target while interpolating (26.3 getClientPosition())
    let e = st.store.e(vehicle);
    let current = if e.is_interpolating() { e.interpolation_position() } else { e.position };
    if target.distance_to(current) > 1.0E-5f32 as f64 {
        if let Some(i) = &mut st.store.e_mut(vehicle).interpolation {
            if i.has_active_interpolation() {
                i.cancel();
            }
        }
        st.abs_snap_to(cx, vehicle, target, p.y_rot, p.x_rot);
    }
    // connection.send(ServerboundMoveVehiclePacket.fromEntity(vehicle))
    let out = st.move_vehicle_out(vehicle);
    cx.player.out.push(out);
}

fn handle_entity_event(st: &mut State, cx: &mut Ctx, h: H, event: i8) {
    if Some(h) == st.player {
        // Player.handleEntityEvent 9: completeUsingItem() is item-use logic (interact module).
        return;
    }
    let (living, is_boat) = { let e = st.store.e(h); (e.info.living, e.kind == Kind::Boat) };
    if living && event == 3 {
        // LivingEntity.handleEntityEvent(3): setHealth(0); die(generic) -> setPose(DYING)
        set_data(st.store.e_mut(h), data_id::HEALTH, EntityData::Float(0.0));
        st.set_pose(cx, h, pose::DYING);
    }
    if is_boat && (event == 71 || event == 72) && cx.v >= golem::version::Version::V26_3 {
        // 26.3 AbstractBoat.handleEntityEvent -> handleBubbleColumnEffect(dragDown): only a boat
        // the client simulates (canSimulateMovement) changes its motion
        if st.is_local_instance_authoritative(h) {
            let e = st.store.e_mut(h);
            let m = e.delta_movement;
            e.delta_movement = if event == 71 { m.add(0.0, -0.7, 0.0) } else { Vec3::new(m.x, 0.6, m.z) };
            if let Some(body) = &mut e.body {
                body.set_delta_movement(e.delta_movement);
            }
        }
    }
}

/// An `AbstractHorse` whose ridden movement is ported (`Camel`'s own travel, dash and sitting
/// are not; it stays server driven).
pub(crate) fn is_simulated_horse(e: &Entity) -> bool {
    e.info.is("AbstractHorse") && !e.info.is("Camel")
}

/// The ridden-mob classes whose movement the client simulates when the local player controls
/// them.
pub(crate) fn simulated_mount(e: &Entity) -> Option<golem_sim::vehicle::MountKind> {
    use golem_sim::vehicle::MountKind;
    if is_simulated_horse(e) {
        Some(MountKind::Horse)
    } else if e.info.is("Pig") {
        Some(MountKind::Pig)
    } else if e.info.is("Camel") {
        Some(MountKind::Camel)
    } else if e.info.is("Strider") {
        Some(MountKind::Strider)
    } else if e.info.is("HappyGhast") {
        Some(MountKind::HappyGhast)
    } else {
        None
    }
}
