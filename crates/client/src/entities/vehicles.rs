//! Vehicles: where riders sit (`positionRider`, attachment points) and the client-authoritative
//! simulation of the vehicle the local player controls (`AbstractBoat.tick()`; the physics
//! itself lives in `golem_sim::vehicle`).

use super::entity::{Entity, H};
use super::kinds::Kind;
use super::{Ctx, State};
use golem_math::{mth, Vec3};
use golem_proto::cb::entity_data::EntityData;
use golem_sim::vehicle::{BoatRiders, HorseTick, MountKind, MountTraits};
use golem_sim::{Body, LocalPlayer, Out};

pub(super) fn sim_ver(v: golem::version::Version) -> golem_sim::Ver {
    match v {
        golem::version::Version::V26_1 => golem_sim::Ver::V26_1,
        golem::version::Version::V26_2 => golem_sim::Ver::V26_2,
        golem::version::Version::V26_3 => golem_sim::Ver::V26_3,
    }
}

/// Copy what packets and interpolation may have changed on the store entity into its body.
fn sync_to_body(e: &Entity, body: &mut LocalPlayer) {
    let p = body.position();
    if p.x != e.position.x || p.y != e.position.y || p.z != e.position.z {
        body.set_pos(e.position.x, e.position.y, e.position.z);
    }
    body.set_y_rot(e.y_rot);
    body.set_x_rot(e.x_rot);
    body.set_delta_movement(e.delta_movement);
}

impl State {
    /// Copy the body's result back into the store entity (position through `setPos`, so the
    /// entity section follows).
    fn sync_from_body(&mut self, cx: &mut Ctx, h: H, body: &LocalPlayer) {
        self.set_pos(cx, h, body.position());
        let e = self.store.e_mut(h);
        e.bb = body.get_bounding_box();
        e.y_rot = body.get_y_rot();
        e.x_rot = body.get_x_rot();
        e.delta_movement = body.get_delta_movement();
        e.on_ground = body.on_ground();
    }

    /// `Entity.setOnGround(onGround)` from a move packet (`handleMoveEntity`,
    /// `handleEntityPositionSync`, `handleTeleportEntity`): `onGround = onGround;
    /// checkSupportingBlock(onGround, null)`. A mount the client may later simulate keeps both in
    /// its body, run here at packet time (the supporting block depends on the position then and
    /// on the previous call), so its first ridden tick starts from the packets' ground state.
    pub(super) fn set_on_ground(&mut self, cx: &mut Ctx, h: H, on_ground: bool) {
        self.store.e_mut(h).on_ground = on_ground;
        let e = self.store.e(h);
        if e.kind != Kind::Living || super::handlers::simulated_mount(e).is_none() {
            return;
        }
        let mut body = match self.store.e_mut(h).body.take() {
            Some(b) if b.body == Body::Mount => b,
            _ => self.new_mount_body(cx, h),
        };
        sync_to_body(self.store.e(h), &mut body);
        {
            let w = self.world(cx, Some(h));
            body.set_on_ground(&w, on_ground);
        }
        self.store.e_mut(h).body = Some(body);
    }

    /// The client tick of a non-living entity the client moves itself (`golem_sim::remote`): the
    /// store entity's state goes into its body (created with the class's `traits` on the first
    /// tick, then kept: stuck multiplier, supporting block, fluid state carry over), `tick` runs
    /// the class's `tick()` on it and returns whether the entity is still there (false: discarded),
    /// and the result comes back to the store entity.
    pub(super) fn remote_tick(
        &mut self,
        cx: &mut Ctx,
        h: H,
        traits: golem_sim::RemoteTraits,
        tick: impl FnOnce(&mut LocalPlayer, &super::world::EntityWorld<'_>, &Entity) -> bool,
    ) {
        let mut body = match self.store.e_mut(h).body.take() {
            Some(b) => b,
            None => {
                let e = self.store.e(h);
                let mut b = Box::new(LocalPlayer::new_remote_body(sim_ver(cx.v), e.dimensions, traits));
                b.snap_to(e.position.x, e.position.y, e.position.z, e.y_rot, e.x_rot);
                b
            }
        };
        // tickNonPassenger: setOldPosAndRot(); tickCount++ (done on the store entity)
        let e = self.store.e(h);
        sync_to_body(e, &mut body);
        body.no_gravity = e.info.acc("Entity", "DATA_NO_GRAVITY").map(|a| e.data_bool(a)).unwrap_or(false);
        body.set_old_pos_and_rot();
        body.tick_count = e.tick_count;
        body.first_tick = e.first_tick;
        let on_ground = e.on_ground;
        let alive = {
            let w = self.world(cx, Some(h));
            // a move packet's setOnGround(onGround) (checkSupportingBlock with no movement)
            if body.on_ground() != on_ground {
                body.set_on_ground(&w, on_ground);
            }
            tick(&mut body, &w, self.store.e(h))
        };
        if !alive {
            self.remove_entity(cx, h);
            return;
        }
        self.sync_from_body(cx, h, &body);
        self.store.e_mut(h).first_tick = body.first_tick;
        self.store.e_mut(h).body = Some(body);
    }

    /// `FallingBlockEntity.tick()` on the client.
    pub(super) fn falling_block_tick(&mut self, cx: &mut Ctx, h: H) {
        let state = golem_sim::StateId(self.store.e(h).falling_block_state as u16);
        self.remote_tick(cx, h, golem_sim::RemoteTraits::FALLING_BLOCK, |b, w, _| b.falling_block_tick(w, state));
    }

    /// `PrimedTnt.tick()` on the client: the fuse counts down in the synched data and the
    /// entity discards itself when it runs out.
    pub(super) fn primed_tnt_tick(&mut self, cx: &mut Ctx, h: H) {
        let Some(acc) = self.store.e(h).info.acc("PrimedTnt", "DATA_FUSE_ID") else { return };
        let fuse = match self.store.e(h).data(acc) {
            Some(EntityData::Int(f)) => *f,
            _ => 80,
        };
        let mut left = fuse;
        self.remote_tick(cx, h, golem_sim::RemoteTraits::PRIMED_TNT, |b, w, _| {
            left = b.primed_tnt_tick(w, fuse);
            left > 0
        });
        if left > 0 {
            if let Some(e) = self.store.get_mut(h) {
                e.set_data(acc, EntityData::Int(left));
            }
        }
    }

    /// `ItemEntity.tick()` on the client.
    pub(super) fn item_entity_tick(&mut self, cx: &mut Ctx, h: H) {
        // Entity.baseTick -> checkBelowWorld(): onBelowWorld() discards a non-living entity
        if self.store.e(h).position.y < (cx.level.min_y - 64) as f64 {
            self.remove_entity(cx, h);
            return;
        }
        self.remote_tick(cx, h, golem_sim::RemoteTraits::ITEM, |b, w, e| {
            let empty = match e.info.acc("ItemEntity", "DATA_ITEM").and_then(|a| e.data(a)) {
                Some(EntityData::ItemStack(s)) => s.is_empty(),
                _ => true,
            };
            b.item_entity_tick(w, empty, e.id)
        });
    }

    /// `AbstractBoat.tick()`
    pub(super) fn boat_tick(&mut self, cx: &mut Ctx, h: H) {
        // oldStatus = status; status = getStatus(); outOfControlTicks
        {
            let e = self.store.e(h);
            let (bb, mut b) = (e.bb, e.boat);
            let w = self.world(cx, Some(h));
            b.tick_status(&w, &bb);
            self.store.e_mut(h).boat = b;
        }
        let authoritative = self.is_local_instance_authoritative(h);
        if !authoritative {
            self.store.e_mut(h).body = None;
            // super.tick() -> baseTick()
            self.base_tick(cx, h);
            if self.store.get(h).is_none() {
                return;
            }
            // interpolation.interpolate()
            self.interpolate_in_tick(cx, h);
            let e = self.store.e_mut(h);
            e.delta_movement = Vec3::ZERO;
            if cx.v >= golem::version::Version::V26_3 {
                e.boat.delta_rotation = 0.0;
            }
        } else {
            let mut body = match self.store.e_mut(h).body.take() {
                Some(b) => b,
                None => {
                    let e = self.store.e(h);
                    let mut b = Box::new(LocalPlayer::new_body(sim_ver(cx.v), Body::Boat, e.dimensions));
                    b.snap_to(e.position.x, e.position.y, e.position.z, e.y_rot, e.x_rot);
                    b.first_tick = e.first_tick;
                    b
                }
            };
            // tickNonPassenger: setOldPosAndRot(); tickCount++ (already done on the store entity)
            sync_to_body(self.store.e(h), &mut body);
            body.set_old_pos_and_rot();
            body.tick_count = self.store.e(h).tick_count;
            // super.tick() -> baseTick()
            {
                let w = self.world(cx, Some(h));
                body.boat_base_tick(&w);
            }
            {
                let e = self.store.e_mut(h);
                e.delta_movement = body.get_delta_movement();
                e.first_tick = false;
                if e.boarding_cooldown > 0 {
                    e.boarding_cooldown -= 1;
                }
            }
            // interpolation.interpolate()
            self.interpolate_in_tick(cx, h);
            sync_to_body(self.store.e(h), &mut body);
            let e = self.store.e(h);
            let first = e.passengers.first().and_then(|p| self.store.get(*p));
            let first_is_player = first.map(|p| matches!(p.kind, Kind::LocalPlayer | Kind::RemotePlayer)).unwrap_or(false);
            let controller = self.controlling_passenger(h).and_then(|p| self.store.get(p));
            let riders = BoatRiders {
                is_vehicle: e.is_vehicle(),
                first_is_player,
                controller_is_player: controller.map(|p| matches!(p.kind, Kind::LocalPlayer | Kind::RemotePlayer)).unwrap_or(false),
                has_controller: controller.is_some(),
            };
            let mut b = e.boat;
            let (acc_left, acc_right) = (e.info.acc("AbstractBoat", "DATA_ID_PADDLE_LEFT").unwrap_or(11), e.info.acc("AbstractBoat", "DATA_ID_PADDLE_RIGHT").unwrap_or(12));
            b.paddle_left = e.data_bool(acc_left);
            b.paddle_right = e.data_bool(acc_right);
            {
                let w = self.world(cx, Some(h));
                // floatBoat(); controlBoat(); sendPacketToServer(new ServerboundPaddleBoatPacket(...)); move(SELF, deltaMovement)
                let (left, right) = body.boat_float_and_control(&w, &mut b, riders);
                cx.player.out.push(Out::PaddleBoat { left, right });
                body.boat_move(&w, &mut b);
                // applyEffectsFromBlocks() twice
                body.boat_apply_effects_from_blocks(&w);
            }
            self.sync_from_body(cx, h, &body);
            let e = self.store.e_mut(h);
            e.boat = b;
            set_bool(e, acc_left, b.paddle_left);
            set_bool(e, acc_right, b.paddle_right);
            e.body = Some(body);
        }
        self.boat_push(cx, h);
    }

    /// The tail of `AbstractBoat.tick()`: `level.getEntities(this, bb.inflate(0.2, -0.01, 0.2),
    /// pushableBy(this))`; on the client only the local player qualifies.
    fn boat_push(&mut self, cx: &mut Ctx, h: H) {
        let e = self.store.e(h);
        let area = e.bb.inflate(0.2f32 as f64, -0.01f32 as f64, 0.2f32 as f64);
        if self.player_pushable_by(cx, h, &area) {
            let pl = self.player.unwrap();
            // if (!entity.hasPassenger(this)) this.push(entity)
            if !self.store.e(pl).passengers.contains(&h) {
                // AbstractBoat.push(entity): entity.getBoundingBox().minY <= this.getBoundingBox().minY
                if cx.player.get_bounding_box().min_y <= self.store.e(h).bb.min_y {
                    self.boat_pushed_by_player(cx, h, pl);
                    self.push_player(cx, h);
                }
            }
        }
    }

    /// The boat's own half of `Entity.push(entity)` (`this` = the boat, `entity` = the local
    /// player): `if (!this.isVehicle() && this.isPushable()) this.push(-xa, 0.0, -za)`
    /// (`AbstractBoat.isPushable()` is true). The player's half is `push_player`.
    fn boat_pushed_by_player(&mut self, cx: &mut Ctx, h: H, pl: H) {
        // isPassengerOfSameVehicle
        if self.root_vehicle(pl) == self.root_vehicle(h) {
            return;
        }
        let p = cx.player.position();
        let e = self.store.e_mut(h);
        if cx.player.no_physics || e.no_physics {
            return;
        }
        let mut xa = p.x - e.position.x;
        let mut za = p.z - e.position.z;
        let mut dd = mth::abs_max(xa, za);
        if dd >= 0.01f32 as f64 {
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
            if !e.is_vehicle() {
                // Entity.push(xa, ya, za): setDeltaMovement(getDeltaMovement().add(xa, ya, za))
                e.delta_movement = e.delta_movement.add(-xa, 0.0, -za);
            }
        }
    }

    /// The tail of `AbstractBoat.positionRider(passenger, moveFunction)`: riders turn with the
    /// boat and stay within 105 degrees of its heading.
    pub(super) fn boat_turn_rider(&mut self, cx: &mut Ctx, boat: H, passenger: H) {
        let b = self.store.e(boat);
        let p = self.store.e(passenger);
        // passenger.is(EntityTypeTags.CAN_TURN_IN_BOATS)
        if cx.tags.contains(cx.v, "entity_type", "can_turn_in_boats", p.type_id as u32) {
            return;
        }
        let (delta_rotation, boat_y_rot) = (b.boat.delta_rotation, b.y_rot);
        // passenger instanceof Animal && getPassengers().size() == getMaxPassengers()
        let max_passengers = if b.info.is("AbstractChestBoat") { 1 } else { 2 };
        let animal_offset = (p.info.animal && b.passengers.len() == max_passengers).then(|| if p.id % 2 == 0 { 90.0f32 } else { 270.0 });
        if Some(passenger) == self.player {
            cx.player.boat_turn_rider(delta_rotation);
            return;
        }
        if cx.v >= golem::version::Version::V26_3 {
            // 26.3: only a local-authoritative passenger turns with the boat; clampRotation then
            // aligns the body (animals sit sideways when the boat is full) and limits the yaw
            let turns = self.is_local_instance_authoritative(passenger);
            let is_mob = self.store.e(passenger).info.is("Mob");
            let body_y_rot = match animal_offset {
                Some(offset) => boat_y_rot + offset,
                None => boat_y_rot,
            };
            let e = self.store.e_mut(passenger);
            if turns {
                e.set_y_rot(e.y_rot + delta_rotation);
                e.y_head_rot += delta_rotation;
            }
            e.y_body_rot = body_y_rot;
            if is_mob {
                // setYRot(bodyYRot); clampHeadRotationToBody() (head: render state for others)
                e.set_y_rot(body_y_rot);
            } else {
                let delta = mth::wrap_degreesf(e.y_rot - body_y_rot);
                let target_delta = mth::clampf(delta, -105.0, 105.0);
                e.set_y_rot(e.y_rot + target_delta - delta);
            }
            return;
        }
        let e = self.store.e_mut(passenger);
        e.set_y_rot(e.y_rot + delta_rotation);
        e.y_head_rot += delta_rotation;
        // clampRotation(passenger)
        e.y_body_rot = boat_y_rot;
        let delta = mth::wrap_degreesf(e.y_rot - boat_y_rot);
        let target_delta = mth::clampf(delta, -105.0, 105.0);
        e.y_rot_o += target_delta - delta;
        e.set_y_rot(e.y_rot + target_delta - delta);
        e.y_head_rot = e.y_rot;
        if let Some(offset) = animal_offset {
            e.y_body_rot += offset;
            e.y_head_rot += offset;
        }
    }

    /// `AbstractHorse.tick()` for a horse the local player controls (the client simulates it:
    /// `isLocalInstanceAuthoritative()`).
    pub(super) fn horse_tick(&mut self, cx: &mut Ctx, h: H) {
        let mut body = match self.store.e_mut(h).body.take() {
            Some(b) if b.body == Body::Mount => b,
            _ => self.new_mount_body(cx, h),
        };
        // tickNonPassenger: setOldPosAndRot(); tickCount++ (already done on the store entity)
        sync_to_body(self.store.e(h), &mut body);
        body.set_old_pos_and_rot();
        {
            let e = self.store.e(h);
            body.tick_count = e.tick_count;
            body.mount.is_vehicle = e.is_vehicle();
            body.handle_health_data(e.health());
        }
        // Strider.tick(): setSuffocating(...) before super.tick()
        let e = self.store.e(h);
        let no_ai = e.info.acc("Mob", "DATA_MOB_FLAGS_ID").is_some_and(|id| e.data_byte(id) & 1 != 0);
        let suffocating_id = e.info.acc("Strider", "DATA_SUFFOCATING");
        if let Some(id) = suffocating_id {
            let w = self.world(cx, Some(h));
            if let Some(s) = body.strider_pre_tick(&w, no_ai) {
                if self.store.e(h).data_bool(id) != s {
                    self.store.e_mut(h).set_data(id, EntityData::Boolean(s));
                }
            }
        }
        // super.tick() -> baseTick()
        self.base_tick(cx, h);
        if self.store.get(h).is_none() {
            return;
        }
        {
            let w = self.world(cx, Some(h));
            body.mount_base_tick(&w);
        }
        {
            let e = self.store.e_mut(h);
            e.delta_movement = body.get_delta_movement();
            // LivingEntity.baseTick: yHeadRotO = yHeadRot; yRotO = getYRot(); xRotO = getXRot()
            e.y_head_rot_o = e.y_head_rot;
        }
        // aiStep(): if (isInterpolating()) interpolation.interpolate()
        if self.store.e(h).is_interpolating() {
            self.interpolate_in_tick(cx, h);
        }
        {
            let e = self.store.e_mut(h);
            if e.lerp_head_steps > 0 {
                e.lerp_head_rotation_step();
                e.lerp_head_steps -= 1;
            }
        }
        sync_to_body(self.store.e(h), &mut body);
        let rider = match self.controlling_passenger(h) {
            Some(p) if Some(p) == self.player => Some(cx.player.rider_input()),
            _ => None,
        };
        let e = self.store.e(h);
        let kind = super::handlers::simulated_mount(e).unwrap_or(MountKind::Horse);
        let flags_id = horse_flags_id(e);
        let flags = if kind == MountKind::Horse { e.data_byte(flags_id) as u8 } else { 0 };
        let boost_time_total = e.info.acc("Pig", "DATA_BOOST_TIME").or_else(|| e.info.acc("Strider", "DATA_BOOST_TIME")).map(|id| e.data_int(id, 0)).unwrap_or(0);
        let camel = kind == MountKind::Camel;
        let dash_id = e.info.acc("Camel", "DASH");
        let mut t = HorseTick {
            flags,
            saddled: e.saddled,
            alive: e.is_alive(),
            rider,
            kind,
            steering: e.steering,
            boost_time_total,
            camel_refuse_to_move: camel && self.camel_refuse_to_move(e),
            camel_sitting_still: camel && State::camel_sitting(e) && !self.camel_in_pose_transition(e),
            camel_stood_up: false,
            camel_dashing: dash_id.is_some_and(|id| e.data_bool(id)),
            strider_suffocating: suffocating_id.is_some_and(|id| e.data_bool(id)),
            no_ai,
            baby: e.is_baby(),
            body_rot: None,
        };
        let mut horse = e.horse;
        {
            let w = self.world(cx, Some(h));
            body.horse_tick(&w, &mut horse, &mut t);
        }
        self.sync_from_body(cx, h, &body);
        if let Some(id) = dash_id {
            if t.camel_dashing != self.store.e(h).data_bool(id) {
                // setDashing(flag): entityData.set(DASH, flag) (onSyncedDataUpdated runs on set)
                self.store.e_mut(h).set_data(id, EntityData::Boolean(t.camel_dashing));
            }
        }
        if t.camel_stood_up {
            // Camel.standUp(): setPose(STANDING); resetLastPoseChangeTick(gameTime)
            self.set_pose(cx, h, super::entity::pose::STANDING);
            if let Some(id) = self.store.e(h).info.acc("Camel", "LAST_POSE_CHANGE_TICK") {
                let t = self.game_time;
                self.store.e_mut(h).set_data(id, EntityData::Long(t));
            }
            // the pose change refreshed the dimensions; the body (out of the store this tick)
            // takes them too
            let d = self.store.e(h).dimensions;
            body.set_body_dimensions(d);
            self.store.e_mut(h).bb = body.get_bounding_box();
        }
        let e = self.store.e_mut(h);
        e.horse = horse;
        e.steering = t.steering;
        if kind == MountKind::Horse && t.flags != e.data_byte(flags_id) as u8 {
            e.set_data(flags_id, EntityData::Byte(t.flags as i8));
        }
        if rider.is_some() {
            // tickRidden: yRotO = yBodyRot = yHeadRot = getYRot() (HappyGhast: its turned yaw)
            let r = t.body_rot.unwrap_or(e.y_rot);
            e.y_body_rot = r;
            e.y_head_rot = r;
        }
        e.y_rot_o = body.y_rot_o;
        e.body = Some(body);
        if e.scale_dirty {
            e.scale_dirty = false;
            self.refresh_dimensions(h);
        }
    }

    /// A simulation body for a horse: its type's dimensions and attributes
    /// (`DefaultAttributes.getSupplier(type)` plus every synced snapshot).
    fn new_mount_body(&self, cx: &Ctx, h: H) -> Box<LocalPlayer> {
        let e = self.store.e(h);
        let mut b = Box::new(LocalPlayer::new_body(sim_ver(cx.v), Body::Mount, e.dimensions));
        b.snap_to(e.position.x, e.position.y, e.position.z, e.y_rot, e.x_rot);
        b.first_tick = e.first_tick;
        let data = golem::data::get(cx.v);
        for &(id, base) in data.default_attributes(e.type_id as u32).unwrap_or(&[]) {
            let Some(name) = data.registry_name("attribute", id) else { continue };
            if let Some(a) = golem_sim::Attribute::from_path(name.strip_prefix("minecraft:").unwrap_or(name)) {
                b.handle_update_attribute(a, base, &[]);
            }
        }
        for (a, base, mods) in &e.attribute_snapshots {
            b.handle_update_attribute(*a, *base, mods);
        }
        b.mount = MountTraits {
            // getWaterSlowDown()
            water_slow_down: if e.info.is("SkeletonHorse") { 0.96 } else { 0.8 },
            float_while_ridden: cx.tags.contains(cx.v, "entity_type", "can_float_while_ridden", e.type_id as u32),
            is_vehicle: e.is_vehicle(),
            ridden_speed: 0.0,
            stands_on_lava: e.info.is("Strider"),
        };
        b
    }

    /// The part of `AbstractHorse.tick()` every horse runs (the stand animation moves riders).
    pub(super) fn horse_tick_tail(&mut self, h: H) {
        let e = self.store.e_mut(h);
        let flags_id = horse_flags_id(e);
        let mut flags = e.data_byte(flags_id) as u8;
        e.horse.tick_tail(&mut flags);
        if flags != e.data_byte(flags_id) as u8 {
            e.set_data(flags_id, EntityData::Byte(flags as i8));
        }
        // Camel.tick(): the dash flag ends once the camel lands; dashCooldown counts down
        if let Some(dash) = e.info.acc("Camel", "DASH") {
            let in_liquid = false; // remote camels: fluid state is not tracked (only matters while dashing in water)
            if e.data_bool(dash) && e.horse.dash_cooldown < 50 && (e.on_ground || in_liquid || e.is_passenger()) {
                e.set_data(dash, EntityData::Boolean(false));
            }
            if e.horse.dash_cooldown > 0 {
                e.horse.dash_cooldown -= 1;
            }
        }
    }

    /// `PlayerRideableJumping.onPlayerJump(power)` on the controlled vehicle.
    pub(super) fn on_player_jump(&mut self, vehicle: H, power: i32) {
        let Some(e) = self.store.get(vehicle) else { return };
        if !e.info.is("AbstractHorse") {
            return;
        }
        // Camel.onPlayerJump: only when saddled, the dash has cooled down and it stands on ground
        if e.info.is("Camel") && !(e.saddled && e.horse.dash_cooldown <= 0 && e.on_ground) {
            return;
        }
        // standIfPossible(): canPerformRearing() && isEffectiveAi() (= isLocalInstanceAuthoritative() && !isNoAi())
        let no_ai = e.info.acc("Mob", "DATA_MOB_FLAGS_ID").map(|id| e.data_byte(id) & 1 != 0).unwrap_or(false);
        let effective_ai = self.is_local_instance_authoritative(vehicle) && !no_ai;
        // canPerformRearing(): false for Llama and Camel
        let can_perform_rearing = !e.info.is("Llama") && !e.info.is("Camel");
        let saddled = e.saddled;
        let e = self.store.e_mut(vehicle);
        let flags_id = horse_flags_id(e);
        let mut flags = e.data_byte(flags_id) as u8;
        e.horse.on_player_jump(&mut flags, saddled, power, can_perform_rearing, effective_ai);
        if flags != e.data_byte(flags_id) as u8 {
            e.set_data(flags_id, EntityData::Byte(flags as i8));
        }
    }

    /// `vehicle.getPassengerRidingPosition(passenger)`
    pub(super) fn passenger_riding_position(&self, vehicle: H, passenger: H) -> Vec3 {
        let v = self.store.e(vehicle);
        v.position.add_vec(self.passenger_attachment_point(vehicle, passenger))
    }

    /// `getPassengerAttachmentPoint(passenger, dimensions, scale)`
    fn passenger_attachment_point(&self, vehicle: H, passenger: H) -> Vec3 {
        let v = self.store.e(vehicle);
        let index = v.passengers.iter().position(|p| *p == passenger).unwrap_or(0);
        match v.kind {
            Kind::Boat => {
                // AbstractBoat.getPassengerAttachmentPoint
                let chest = v.info.is("AbstractChestBoat");
                let mut offset: f32 = if chest { 0.15 } else { 0.0 };
                if v.passengers.len() > 1 {
                    offset = if index == 0 { 0.2 } else { -0.6 };
                    if self.store.get(passenger).map(|p| p.info.animal).unwrap_or(false) {
                        offset += 0.2f32;
                    }
                }
                // rideHeight(dimensions): Boat/ChestBoat height / 3.0F; Raft/ChestRaft height * 0.8888889F
                let raft = v.info.is("Raft") || v.info.is("ChestRaft");
                let ride_height: f32 = if raft { v.dimensions.height * 0.8888889f32 } else { v.dimensions.height / 3.0f32 };
                Vec3::new(0.0, ride_height as f64, offset as f64).y_rot(-v.y_rot * mth::DEG_TO_RAD)
            }
            _ => {
                // getDefaultPassengerAttachmentPoint: attachments.getClamped(PASSENGER, index, yRot)
                // the baby variant's attachments already include the age scale
                let (facts, baby_facts) = match v.pose_facts(v.pose()) {
                    Some((p, b)) => (Some(p), b),
                    None => (v.info.pose(v.pose()), false),
                };
                let scale = if baby_facts { if v.info.living && !v.dimensions.fixed { v.scale() } else { 1.0 } } else { self.dimension_scale(v) };
                let base = match facts {
                    Some(p) if !p.passengers.is_empty() => {
                        let point = p.passengers[index.min(p.passengers.len() - 1)];
                        // EntityDimensions.scale -> attachments.scale(width, height, width)
                        let point = if scale != 1.0 { point.multiply(scale as f64, scale as f64, scale as f64) } else { point };
                        point.y_rot(-v.y_rot * mth::DEG_TO_RAD)
                    }
                    _ => Vec3::new(0.0, v.dimensions.height as f64, 0.0),
                };
                if v.info.is("Camel") {
                    return self.camel_passenger_attachment_point(v, passenger, index, scale);
                }
                if v.info.is("Strider") {
                    // Strider.getPassengerAttachmentPoint (client): bobs with the walk animation
                    let anim_speed = golem_math::java::minf(0.25, v.horse.walk.speed);
                    let anim_pos = v.horse.walk.position();
                    let offset = 0.12f32 * mth::cosf(anim_pos * 1.5f32) * 2.0f32 * anim_speed;
                    return base.add(0.0, (offset * scale) as f64, 0.0);
                }
                if v.info.is("AbstractHorse") {
                    // AbstractHorse.getPassengerAttachmentPoint: the rider leans back while it rears
                    let stand = v.horse.stand_anim_o as f64;
                    base.add_vec(Vec3::new(0.0, 0.15 * stand * scale as f64, -0.7 * stand * scale as f64).y_rot(-v.y_rot * mth::DEG_TO_RAD))
                } else {
                    base
                }
            }
        }
    }

    /// `Camel.getPassengerAttachmentPoint(passenger, dimensions, scale)`
    fn camel_passenger_attachment_point(&self, v: &Entity, passenger: H, index: usize, scale: f32) -> Vec3 {
        let driver = index == 0;
        let mut offset = 0.5f32;
        let height = if v.removed { 0.01f32 } else { self.camel_body_anchor_y_offset(v, driver, scale) as f32 };
        if v.passengers.len() > 1 {
            if !driver {
                offset = -0.7;
            }
            if self.store.get(passenger).is_some_and(|p| p.info.animal) {
                offset += 0.2;
            }
        }
        Vec3::new(0.0, height as f64, (offset * scale) as f64).y_rot(-v.y_rot * mth::DEG_TO_RAD)
    }

    /// `Camel.getBodyAnchorAnimationYOffset(isFront, partialTicks = 0, dimensions, scale)`
    fn camel_body_anchor_y_offset(&self, v: &Entity, is_front: bool, scale: f32) -> f64 {
        // 26.1.x: dimensions.height() - 0.375F * scale; 26.2+: an age-dependent constant
        let age_sit_y_offset = if self.v_26_1 { (0.375f32 * scale) as f64 } else if v.is_baby() { 0.09375 } else { 0.375 };
        let mut base_sit_offset = v.dimensions.height as f64 - age_sit_y_offset;
        let sitting_height_difference = scale * 1.43f32;
        let vertical_drop = sitting_height_difference - scale * 0.2f32;
        let bottom_point = sitting_height_difference - vertical_drop;
        let in_transition = self.camel_in_pose_transition(v);
        let sitting = State::camel_sitting(v);
        if in_transition {
            let animation_duration = if sitting { 40 } else { 52 };
            let (half_point, flex_point_offset) = if sitting {
                (28, if is_front { 0.5f32 } else { 0.1 })
            } else {
                (if is_front { 24 } else { 32 }, if is_front { 0.6f32 } else { 0.35 })
            };
            let pose_time = mth::clampf(self.camel_pose_time(v) as f32 + 0.0, 0.0, animation_duration as f32);
            let first_part = pose_time < half_point as f32;
            let part = if first_part { pose_time / half_point as f32 } else { (pose_time - half_point as f32) / (animation_duration - half_point) as f32 };
            let flex_point = sitting_height_difference - flex_point_offset * vertical_drop;
            base_sit_offset += if sitting {
                mth::lerpf(part, if first_part { sitting_height_difference } else { flex_point }, if first_part { flex_point } else { bottom_point })
            } else {
                mth::lerpf(part, if first_part { bottom_point - sitting_height_difference } else { bottom_point - flex_point }, if first_part { bottom_point - flex_point } else { 0.0 })
            } as f64;
        }
        if sitting && !in_transition {
            base_sit_offset += bottom_point as f64;
        }
        base_sit_offset
    }

    /// The factor `EntityDimensions.scale` was applied with to get the entity's current
    /// dimensions from the pose's default ones (`getScale()` times the age scale).
    fn dimension_scale(&self, e: &Entity) -> f32 {
        if e.info.living && !e.dimensions.fixed {
            e.scale() * e.age_scale()
        } else {
            1.0
        }
    }

    /// `passenger.getVehicleAttachmentPoint(vehicle)`: `getAttachments().get(VEHICLE, 0, yRot)`.
    pub(super) fn vehicle_attachment_point(&self, cx: &Ctx, passenger: H) -> Vec3 {
        let e = self.store.e(passenger);
        let (pose, y_rot, scale) = if Some(passenger) == self.player {
            (cx.player.pose() as i32, cx.player.get_y_rot(), cx.player.scale_now())
        } else {
            (e.pose(), e.y_rot, self.dimension_scale(e))
        };
        let Some(p) = e.info.pose(pose) else { return Vec3::ZERO };
        let point = if scale != 1.0 && !p.dimensions.fixed { p.vehicle.multiply(scale as f64, scale as f64, scale as f64) } else { p.vehicle };
        point.y_rot(-y_rot * mth::DEG_TO_RAD)
    }
}

fn set_bool(e: &mut Entity, id: u8, value: bool) {
    e.set_data(id, EntityData::Boolean(value));
}

/// `AbstractHorse.DATA_ID_FLAGS`
fn horse_flags_id(e: &Entity) -> u8 {
    e.info.acc("AbstractHorse", "DATA_ID_FLAGS").unwrap_or(17)
}
