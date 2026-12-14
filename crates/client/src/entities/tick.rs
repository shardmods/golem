//! `ClientLevel.tickEntities()` and the client-side `tick()` of each entity class.

use super::entity::{pose, H};
use super::kinds::Kind;
use super::{ctx, Ctx, State};
use golem::version::Version;
use golem_proto::cb::entity_data::EntityData;
use crate::client::Client;
use golem_math::{mth, Vec3};
use golem_sim::Out;
use golem_sim::collision::{self, CollisionCtx, Source};

/// `ClientLevel.tickEntities()`
pub(super) fn tick_entities(c: &mut Client) {
    super::equipment::sync_held_sticks(c);
    {
        let Some(mut cx) = ctx!(c) else { return };
        c.entities.sync_player(&mut cx);
    }
    // EntityTickList.forEach iterates the list as it was when the iteration started.
    let snapshot = c.entities.store.tick_snapshot();
    for h in snapshot {
        let Some(e) = c.entities.store.get(h) else { continue };
        // !entity.isRemoved() && !entity.isPassenger() && !tickRateManager.isEntityFrozen(entity)
        if e.removed || e.is_passenger() {
            continue;
        }
        if !c.entities.tick_rate.runs_normally() && !matches!(e.kind, Kind::LocalPlayer | Kind::RemotePlayer) && c.entities.count_player_passengers(h) == 0 {
            continue;
        }
        if Some(h) == c.entities.player {
            // tickNonPassenger(player)
            c.tick_player();
            let Some(mut cx) = ctx!(c) else { return };
            c.entities.sync_player(&mut cx);
        } else {
            tick_non_passenger(c, h);
            {
                let Some(mut cx) = ctx!(c) else { return };
                c.entities.sync_player(&mut cx);
            }
            c.flush_player_out();
        }
    }
    trace_entities(c);
    // level.tick(): tickTime() while the tick rate manager runs normally
    if c.entities.tick_rate.runs_normally() {
        c.entities.game_time = c.entities.game_time.wrapping_add(1);
    }
}

/// Debugging aid: `GOLEM_TRACE_ENTITY=<id>[,<id>...]` (or `all`) prints those entities after every
/// entity tick to stderr (type, position, delta movement, rotation, on ground).
fn trace_entities(c: &Client) {
    static IDS: std::sync::OnceLock<Option<Vec<i32>>> = std::sync::OnceLock::new();
    let Some(ids) = IDS.get_or_init(|| {
        let v = std::env::var("GOLEM_TRACE_ENTITY").ok()?;
        Some(if v == "all" { Vec::new() } else { v.split(',').filter_map(|s| s.trim().parse().ok()).collect() })
    }) else {
        return;
    };
    for h in c.entities.store.tick_snapshot() {
        let Some(e) = c.entities.store.get(h) else { continue };
        if !ids.is_empty() && !ids.contains(&e.id) {
            continue;
        }
        eprintln!(
            "ENT t={} id={} {} pos=({:?},{:?},{:?}) d=({:?},{:?},{:?}) rot=({:?},{:?}) ground={} removed={} pose={} bb={:?}",
            c.entities.game_time, e.id, e.info.name, e.position.x, e.position.y, e.position.z, e.delta_movement.x, e.delta_movement.y,
            e.delta_movement.z, e.y_rot, e.x_rot, e.on_ground, e.removed, e.pose(), e.bb
        );
    }
}

/// `ClientLevel.tickNonPassenger(entity)`
fn tick_non_passenger(c: &mut Client, h: H) {
    {
        let Some(mut cx) = ctx!(c) else { return };
        c.entities.common_tick(&mut cx, h);
        c.entities.tick_entity(&mut cx, h);
    }
    tick_passengers(c, h);
}

/// `for (Entity passenger : entity.getPassengers()) tickPassenger(entity, passenger)`
fn tick_passengers(c: &mut Client, h: H) {
    let Some(e) = c.entities.store.get(h) else { return };
    if e.passengers.is_empty() {
        return;
    }
    let passengers = e.passengers.clone();
    for p in passengers {
        tick_passenger(c, h, p);
    }
}

/// `ClientLevel.tickPassenger(vehicle, entity)`
fn tick_passenger(c: &mut Client, vehicle: H, h: H) {
    let Some(e) = c.entities.store.get(h) else { return };
    if e.removed || e.vehicle != Some(vehicle) {
        let Some(mut cx) = ctx!(c) else { return };
        c.entities.stop_riding(&mut cx, h);
    } else if matches!(e.kind, Kind::LocalPlayer | Kind::RemotePlayer) || e.ticking {
        if Some(h) == c.entities.player {
            // LocalPlayer.tick() runs inside the ride tick
            c.prepare_player_tick();
            {
                let Some(mut cx) = ctx!(c) else { return };
                c.entities.player_ride_tick(&mut cx, vehicle);
            }
            super::sync_hands_busy(c);
        } else {
            let Some(mut cx) = ctx!(c) else { return };
            let st = &mut c.entities;
            st.common_tick(&mut cx, h);
            // Entity.rideTick(): setDeltaMovement(ZERO); tick(); vehicle.positionRider(this)
            st.store.e_mut(h).delta_movement = Vec3::ZERO;
            st.tick_entity(&mut cx, h);
            if let Some(v) = st.store.get(h).and_then(|e| e.vehicle) {
                st.position_rider(&mut cx, v, h);
            }
        }
        tick_passengers(c, h);
    }
}

impl State {
    /// `entity.tick()` for a remote entity.
    fn tick_entity(&mut self, cx: &mut Ctx, h: H) {
        let e = self.store.e(h);
        // the client tick of a class ported in entities::remote (non-living entities the client
        // moves itself)
        if !e.info.living && e.kind != Kind::Boat && e.kind != Kind::LocalPlayer && super::remote::tick(self, cx, h) {
            return;
        }
        let e = self.store.e(h);
        if e.kind == Kind::Living && super::handlers::simulated_mount(e).is_some() && self.is_local_instance_authoritative(h) {
            self.horse_tick(cx, h);
            return;
        }
        match self.store.e(h).kind {
            Kind::Living | Kind::ArmorStand | Kind::Bat | Kind::Parrot | Kind::Shulker | Kind::EnderDragon | Kind::RemotePlayer => self.living_tick(cx, h),
            Kind::Boat => self.boat_tick(cx, h),
            Kind::ExperienceOrb | Kind::Display | Kind::FishingHook | Kind::Minecart => {
                self.base_tick(cx, h);
                if self.store.get(h).is_some() {
                    self.interpolate_in_tick(cx, h);
                }
            }
            // FallingBlockEntity.tick() does not call super.tick()
            Kind::Other if self.store.e(h).info.is("FallingBlockEntity") => self.falling_block_tick(cx, h),
            Kind::Other if self.store.e(h).info.is("PrimedTnt") => self.primed_tnt_tick(cx, h),
            Kind::Other if self.store.e(h).info.is("FireworkRocketEntity") => {
                self.base_tick(cx, h);
                if self.store.get(h).is_some() {
                    self.firework_tick(cx, h);
                }
            }
            Kind::Item => self.item_entity_tick(cx, h),
            Kind::Other => self.base_tick(cx, h),
            Kind::LocalPlayer => {}
        }
    }

    /// The attached branch of `FireworkRocketEntity.tick()`: a rocket attached to a
    /// fall-flying entity boosts it. Only the local player's motion is simulated here; the
    /// rocket's own position (hand offset) and hit test change nothing the client sends.
    fn firework_tick(&mut self, cx: &mut Ctx, h: H) {
        let e = self.store.e(h);
        let Some(acc) = e.info.acc("FireworkRocketEntity", "DATA_ATTACHED_TO_TARGET") else { return };
        // isAttachedToEntity(); attachedToEntity = level.getEntity(id) instanceof LivingEntity
        let Some(EntityData::OptionalUnsignedInt(Some(target))) = e.data(acc) else { return };
        if *target != cx.player_id || self.player.is_none() {
            return;
        }
        if cx.player.is_fall_flying() {
            let look = cx.player.get_look_angle();
            let m = cx.player.get_delta_movement();
            cx.player.set_delta_movement(m.add(
                look.x * 0.1 + (look.x * 1.5 - m.x) * 0.5,
                look.y * 0.1 + (look.y * 1.5 - m.y) * 0.5,
                look.z * 0.1 + (look.z * 1.5 - m.z) * 0.5,
            ));
        }
        // setPos(attachedToEntity position + hand angle); setDeltaMovement(attached's)
        let (p, d) = (cx.player.position(), cx.player.get_delta_movement());
        self.set_pos(cx, h, p);
        self.store.e_mut(h).delta_movement = d;
    }

    /// `Entity.baseTick()`: the parts that change what other code sees of a remote entity.
    pub(super) fn base_tick(&mut self, cx: &mut Ctx, h: H) {
        let e = self.store.e(h);
        // if (isPassenger() && getVehicle().isRemoved()) stopRiding()
        if let Some(v) = e.vehicle {
            if self.store.get(v).map(|v| v.removed).unwrap_or(true) {
                self.stop_riding(cx, h);
            }
        }
        let e = self.store.e_mut(h);
        if e.boarding_cooldown > 0 {
            e.boarding_cooldown -= 1;
        }
        // checkBelowWorld(): Entity.onBelowWorld() discards; LivingEntity only hurts (server side)
        if !e.info.living && e.position.y < (cx.level.min_y - 64) as f64 {
            self.remove_entity(cx, h);
            return;
        }
        self.store.e_mut(h).first_tick = false;
    }

    /// `ClientLevel.tickNonPassenger` / `tickPassenger` before `tick()` / `rideTick()`:
    /// `setOldPosAndRot(); tickCount++`; 26.3 `Entity.commonTick()` also interpolates there.
    fn common_tick(&mut self, cx: &mut Ctx, h: H) {
        self.store.e_mut(h).set_old_pos_and_rot();
        if cx.v >= Version::V26_3 {
            self.interpolate(cx, h);
        }
        let e = self.store.e_mut(h);
        e.tick_count = e.tick_count.wrapping_add(1);
    }

    /// `interpolation.interpolate()` inside a class's `tick()` (up to 26.2; 26.3 runs it in
    /// [`Self::common_tick`]).
    pub(crate) fn interpolate_in_tick(&mut self, cx: &mut Ctx, h: H) {
        if cx.v < Version::V26_3 {
            self.interpolate(cx, h);
        }
    }

    /// `BodyRotationControl.clientTick()` of a mob the client does not simulate: keeps the head
    /// within `getMaxHeadYRot()` of the body while it moves, turns the body after the head
    /// otherwise. (`yHeadRotO`, which `AbstractHorse.addPassenger` snaps a rider to, follows.)
    fn body_rotation_client_tick(&mut self, h: H) {
        let first_passenger_is_mob = {
            let e = self.store.e(h);
            e.passengers.first().and_then(|p| self.store.get(*p)).is_some_and(|p| p.info.mob)
        };
        let controlled = self.controlling_passenger(h).is_some();
        let e = self.store.e_mut(h);
        let info = e.info;
        // classes with their own body control (Phantom, Creaking, HappyGhast, Shulker) are not
        // ported; Camel's skips the control while something controls it
        if ["Phantom", "Creaking", "HappyGhast", "Shulker"].iter().any(|c| info.is(c)) || info.is("Camel") && controlled {
            return;
        }
        // getMaxHeadYRot() (Armadillo: 0 while scared; scared state not tracked)
        let max_head = [("Ravager", 45), ("Breeze", 30), ("Camel", 30), ("Sniffer", 50), ("Dolphin", 1), ("Goat", 15), ("Axolotl", 1), ("Armadillo", 32), ("Frog", 5)]
            .iter()
            .find(|(c, _)| info.is(c))
            .map(|(_, m)| *m)
            .unwrap_or(75) as f32;
        let (xd, zd) = (e.position.x - e.xo, e.position.z - e.zo);
        let mut b = super::entity::BodyRot {
            y_rot: e.y_rot,
            y_body_rot: e.y_body_rot,
            y_head_rot: e.y_head_rot,
            head_stable_time: e.head_stable_time,
            last_stable_y_head_rot: e.last_stable_y_head_rot,
        };
        b.client_tick(xd, zd, first_passenger_is_mob, max_head);
        e.y_body_rot = b.y_body_rot;
        e.y_head_rot = b.y_head_rot;
        e.head_stable_time = b.head_stable_time;
        e.last_stable_y_head_rot = b.last_stable_y_head_rot;
    }

    /// `isInLava()` of an entity the client does not simulate: `EntityFluidInteraction.update` on
    /// its bounding box (`getFluidInteractionBox()`, no vehicle clipping).
    fn entity_in_lava(&self, cx: &mut Ctx, h: H) -> bool {
        let e = self.store.e(h);
        let bx = e.bb.deflate1(0.001);
        let w = self.world(cx, Some(h));
        let mut f = golem_sim::fluid::FluidInteraction::default();
        f.update(&w, super::vehicles::sim_ver(cx.v), Some(&bx), e.bb.min_y, e.block_position.x, e.position.y + e.dimensions.eye_height as f64, e.block_position.z, true);
        f.lava.height > 0.0
    }

    /// `InterpolationHandler.interpolate()` (26.3: `AbstractInterpolationHandler.interpolate()`
    /// with the linear handler)
    pub(crate) fn interpolate(&mut self, cx: &mut Ctx, h: H) {
        let e = self.store.e(h);
        let Some(i) = &e.interpolation else { return };
        if !i.has_active_interpolation() {
            self.store.e_mut(h).interpolation.as_mut().unwrap().cancel();
            return;
        }
        if i.stepped.is_some() {
            self.interpolate_stepped(cx, h);
            return;
        }
        let alpha = 1.0 / i.steps as f64;
        let mut target = i.position;
        let (mut target_y_rot, mut target_x_rot) = (i.y_rot, i.x_rot);
        if let Some(prev) = i.previous_tick_position {
            let delta = e.position.subtract(prev);
            let moved = target.add_vec(delta);
            // 26.3 adjustInterpolationTargetFromDeltas: only a delta longer than sqrt(1e-5F) moves the target
            let unchanged_26_3 = cx.v >= Version::V26_3 && !(delta.length_sqr() > 1.0E-5f32 as f64);
            // The entity has almost always stayed where the last step put it (delta = 0): then
            // `addDelta` changes nothing whatever `noCollision` says, and the (pure) collision
            // query, a fifth of a crowd's CPU, can be skipped. Compared bit for bit (-0.0 + 0.0).
            let unchanged = moved.x.to_bits() == target.x.to_bits() && moved.y.to_bits() == target.y.to_bits() && moved.z.to_bits() == target.z.to_bits();
            if !unchanged && !unchanged_26_3 {
                let bb = e.make_bounding_box_at(moved);
                // level.noCollision(entity, box)
                let source = Source {
                    ctx: CollisionCtx {
                        descending: e.shared_flag(1),
                        entity_bottom: e.position.y,
                        fall_distance: 0.0,
                        can_walk_on_powder_snow: false,
                        falling_block: false,
                    },
                    x: e.position.x,
                    z: e.position.z,
                };
                let w = self.world(cx, Some(h));
                let mut scratch = Vec::new();
                if collision::no_collision(&w, &source, &bb, &mut scratch) {
                    target = moved;
                }
            }
        }
        if let Some((prev_x, prev_y)) = i.previous_tick_rot {
            target_y_rot += e.y_rot - prev_y;
            target_x_rot += e.x_rot - prev_x;
        }
        let x = mth::lerp(alpha, e.position.x, target.x);
        let y = mth::lerp(alpha, e.position.y, target.y);
        let z = mth::lerp(alpha, e.position.z, target.z);
        let new_position = Vec3::new(x, y, z);
        let new_y_rot = mth::rot_lerp(alpha, e.y_rot as f64, target_y_rot as f64) as f32;
        let new_x_rot = mth::lerp(alpha, e.x_rot as f64, target_x_rot as f64) as f32;
        self.set_pos(cx, h, new_position);
        let e = self.store.e_mut(h);
        e.set_rot(new_y_rot, new_x_rot);
        let rot = (e.x_rot, e.y_rot);
        let i = e.interpolation.as_mut().unwrap();
        i.position = target;
        i.y_rot = target_y_rot;
        i.x_rot = target_x_rot;
        i.steps -= 1;
        i.previous_tick_position = Some(new_position);
        i.previous_tick_rot = Some(rot);
    }

    /// 26.3 `AbstractInterpolationHandler.interpolate()` with a `SteppedInterpolationHandler`
    /// (an active interpolation).
    fn interpolate_stepped(&mut self, cx: &mut Ctx, h: H) {
        // adjustInterpolationTargetFromDeltas()
        let e = self.store.e(h);
        let i = e.interpolation.as_ref().unwrap();
        let (last_pos, (last_x, last_y)) = (i.previous_tick_position.unwrap_or(e.position), i.previous_tick_rot.unwrap_or((e.x_rot, e.y_rot)));
        let delta = e.position.subtract(last_pos);
        if delta.length_sqr() > 1.0E-5f32 as f64 {
            // adjustInterpolationPosition(delta): noCollision(makeBoundingBox(target + delta))
            let bb = e.make_bounding_box_at(i.position.add_vec(delta));
            let source = Source {
                ctx: CollisionCtx { descending: e.shared_flag(1), entity_bottom: e.position.y, fall_distance: 0.0, can_walk_on_powder_snow: false, falling_block: false },
                x: e.position.x,
                z: e.position.z,
            };
            let w = self.world(cx, Some(h));
            let mut scratch = Vec::new();
            if collision::no_collision(&w, &source, &bb, &mut scratch) {
                let i = self.store.e_mut(h).interpolation.as_mut().unwrap();
                i.position = i.position.add_vec(delta);
                i.stepped.as_mut().unwrap().add_delta(delta);
            }
        }
        let e = self.store.e_mut(h);
        let (dy, dx) = (e.y_rot - last_y, e.x_rot - last_x);
        let i = e.interpolation.as_mut().unwrap();
        i.y_rot += dy;
        i.x_rot += dx;
        let n = i.interpolation_steps;
        let st = i.stepped.as_mut().unwrap();
        st.add_rotation(dy, dx);
        // doInterpolate(): the point the steps have reached, then advance(getRelativeTickSpeed())
        let (pos, y_rot, x_rot) = st.new_position_and_rotation().unwrap_or((i.position, i.y_rot, i.x_rot));
        // ClientLevel.getRelativeTickSpeed()
        st.advance(self.tick_rate.relative_tick_speed(), n);
        i.steps = st.remaining_steps.len() as i32;
        self.set_pos(cx, h, pos);
        let e = self.store.e_mut(h);
        e.set_rot(y_rot, x_rot);
        // setLastPositionAndRotation()
        let (p, r) = (e.position, (e.x_rot, e.y_rot));
        let i = e.interpolation.as_mut().unwrap();
        i.previous_tick_position = Some(p);
        i.previous_tick_rot = Some(r);
    }

    /// `LivingEntity.tick()` for an entity the client does not simulate (also `RemotePlayer`).
    fn living_tick(&mut self, cx: &mut Ctx, h: H) {
        // LivingEntity.baseTick(): on the first tick a sleeper is put on its bed
        if self.store.e(h).first_tick {
            if let Some(bed) = self.store.e(h).sleeping_pos() {
                self.set_pos(cx, h, Vec3::new(bed.x as f64 + 0.5, bed.y as f64 + 0.6875, bed.z as f64 + 0.5));
            }
        }
        self.base_tick(cx, h);
        if self.store.get(h).is_none() {
            return;
        }
        // Entity.baseTick() -> updateFluidInteraction(): isInLava(), for striders (floatStrider below)
        let strider_in_lava = self.store.e(h).info.is("Strider").then(|| self.entity_in_lava(cx, h));
        {
            // isDeadOrDying() && level.shouldTickDeath(this): tickDeath()
            let e = self.store.e_mut(h);
            if e.health() <= 0.0 {
                e.death_time += 1;
            }
            // LivingEntity.baseTick(): yHeadRotO = yHeadRot; up to 26.2 also yRotO = getYRot();
            // xRotO = getXRot(). 26.3 dropped those two (Entity.commonTick's setOldPosAndRot runs
            // before the interpolation step, so xRotO/yRotO stay the pre-step rotation).
            e.y_head_rot_o = e.y_head_rot;
            if cx.v < Version::V26_3 {
                e.y_rot_o = e.y_rot;
                e.x_rot_o = e.x_rot;
            }
        }
        let kind = self.store.e(h).kind;
        if kind == Kind::RemotePlayer {
            // Player.tick(): noPhysics = isSpectator()
            let spectator = self.is_spectator(self.store.e(h), None);
            self.store.e_mut(h).no_physics = spectator;
        }
        // aiStep()
        if kind == Kind::RemotePlayer {
            // RemotePlayer.aiStep()
            if cx.v < Version::V26_3 && self.store.e(h).is_interpolating() {
                self.interpolate(cx, h);
            }
            let e = self.store.e_mut(h);
            if e.lerp_head_steps > 0 {
                e.lerp_head_rotation_step();
                e.lerp_head_steps -= 1;
            }
            if e.lerp_delta_movement_steps > 0 {
                let n = e.lerp_delta_movement_steps as f64;
                let d = e.delta_movement;
                let l = e.lerp_delta_movement;
                e.delta_movement = d.add((l.x - d.x) / n, (l.y - d.y) / n, (l.z - d.z) / n);
                e.lerp_delta_movement_steps -= 1;
            }
            self.push_entities(cx, h);
        } else if kind != Kind::EnderDragon {
            // LivingEntity.aiStep()
            // 26.3: the interpolation step moved to Entity.commonTick
            let interpolating = self.store.e(h).is_interpolating();
            if interpolating && cx.v < Version::V26_3 {
                self.interpolate(cx, h);
            } else if !interpolating && !self.is_local_instance_authoritative(h) {
                let e = self.store.e_mut(h);
                e.delta_movement = e.delta_movement.scale(0.98);
            }
            let e = self.store.e_mut(h);
            if e.lerp_head_steps > 0 {
                e.lerp_head_rotation_step();
                e.lerp_head_steps -= 1;
            }
            let m = e.delta_movement;
            let (mut dx, mut dy, mut dz) = (m.x, m.y, m.z);
            if m.x.abs() < 0.003 {
                dx = 0.0;
            }
            if m.z.abs() < 0.003 {
                dz = 0.0;
            }
            if m.y.abs() < 0.003 {
                dy = 0.0;
            }
            e.delta_movement = Vec3::new(dx, dy, dz);
            if !matches!(kind, Kind::ArmorStand | Kind::Bat) {
                self.push_entities(cx, h);
            }
        }
        // tickHeadTurn(yBodyRotT): Mob -> bodyRotationControl.clientTick()
        if self.store.e(h).info.mob {
            self.body_rotation_client_tick(h);
        }
        let e = self.store.e_mut(h);
        // if (isSleeping()) setXRot(0.0F)
        if e.sleeping_pos().is_some() {
            e.set_x_rot(0.0);
        }
        // refreshDirtyAttributes(): onAttributeUpdated(SCALE) -> refreshDimensions()
        if e.scale_dirty {
            e.scale_dirty = false;
            self.refresh_dimensions(h);
        }
        if strider_in_lava == Some(true) {
            // Strider.tick(): floatStrider() after super.tick()
            let e = self.store.e(h);
            let bp = e.block_position;
            let above = e.position.y > bp.y as f64 + 0.5 - (1.0E-5f32 as f64);
            if above && cx.level_fluid_is_lava(bp.above()) == Some(false) {
                self.store.e_mut(h).on_ground = true;
            } else {
                let e = self.store.e_mut(h);
                e.delta_movement = e.delta_movement.scale(0.5).add(0.0, 0.05, 0.0);
            }
        }
        if self.store.e(h).info.is("AbstractHorse") {
            self.horse_tick_tail(h);
        }
        // class-specific client animation that changes the box (entities::remote)
        if self.store.get(h).is_some() {
            super::remote::after_living_tick(self, cx, h);
        }
    }

    /// `EntitySelector.pushableBy(pusher).test(local player)` with the bounding box test of
    /// `ClientLevel.getPushableEntities(pusher, boundingBox)`.
    pub(super) fn player_pushable_by(&mut self, cx: &mut Ctx, pusher: H, bb: &golem_math::AABB) -> bool {
        if Some(pusher) == self.player || self.player.is_none() {
            return false;
        }
        if !cx.player.get_bounding_box().intersects(bb) {
            return false;
        }
        // NO_SPECTATORS
        if cx.player.is_spectator() {
            return false;
        }
        let w = self.world(cx, self.player);
        // input.isPushable()
        if !cx.player.is_pushable(&w) {
            return false;
        }
        self.team_allows_push(&self.store.e(pusher).scoreboard_name, cx.player_name)
    }

    /// `LivingEntity.pushEntities()`: on the client the only entity ever pushed is the local
    /// player (`ClientLevel.getPushableEntities`).
    fn push_entities(&mut self, cx: &mut Ctx, h: H) {
        let bb = self.store.e(h).bb;
        if !self.player_pushable_by(cx, h, &bb) {
            return;
        }
        // doPush(player): Parrot does not push players
        if self.store.e(h).kind == Kind::Parrot {
            return;
        }
        self.push_player(cx, h);
    }

    /// `player.push(entity)` (`Entity.push(Entity)` with `this` = the local player).
    pub(super) fn push_player(&mut self, cx: &mut Ctx, h: H) {
        let Some(pl) = self.player else { return };
        // isPassengerOfSameVehicle
        if self.root_vehicle(pl) == self.root_vehicle(h) {
            return;
        }
        let e = self.store.e(h);
        let (x, z, no_physics) = (e.position.x, e.position.z, e.no_physics);
        let w = self.world(cx, self.player);
        cx.player.push_by_entity(&w, x, z, no_physics);
    }

    /// `vehicle.positionRider(passenger)` (`Entity::setPos`).
    pub(crate) fn position_rider(&mut self, cx: &mut Ctx, vehicle: H, passenger: H) {
        let Some(v) = self.store.get(vehicle) else { return };
        if !v.passengers.contains(&passenger) {
            return;
        }
        let position = self.passenger_riding_position(vehicle, passenger);
        let offset = self.vehicle_attachment_point(cx, passenger);
        self.set_pos(cx, passenger, Vec3::new(position.x - offset.x, position.y - offset.y, position.z - offset.z));
        if self.store.e(vehicle).kind == Kind::Boat {
            self.boat_turn_rider(cx, vehicle, passenger);
        }
    }

    /// `LocalPlayer.rideTick()` inside `tickPassenger`.
    fn player_ride_tick(&mut self, cx: &mut Ctx, vehicle: H) {
        // the vehicle has just ticked: what the player's tick reads of it (MoveVehicle,
        // onPassengerTurned, the passenger fluid box) is its state now
        self.refresh_vehicle_state(cx);
        let w = self.world(cx, self.player);
        cx.player.ride_tick(&w);
        // LocalPlayer.rideTick(): boat.setInput(left, right, forward, backward)
        if cx.player.vehicle.map(|v| v.controls_boat).unwrap_or(false) {
            let k = cx.player.input().key_presses;
            self.store.e_mut(vehicle).boat.set_input(k.left, k.right, k.forward, k.backward);
        }
        // jumpableVehicle.onPlayerJump(power)
        if let Some(power) = cx.player.ride_jump.take() {
            self.on_player_jump(vehicle, power);
        }
        if let Some(pl) = self.player {
            if let Some(v) = self.store.e(pl).vehicle {
                self.position_rider(cx, v, pl);
            }
        }
        self.sync_player(cx);
    }

    /// `ServerboundMoveVehiclePacket.fromEntity(vehicle)`
    pub(crate) fn move_vehicle_out(&self, h: H) -> Out {
        let e = self.store.e(h);
        // interpolating vehicles report their interpolation target
        let (p, y_rot, x_rot) = if e.is_interpolating() { (e.interpolation_position(), e.interpolation_y_rot(), e.interpolation_x_rot()) } else { (e.position, e.y_rot, e.x_rot) };
        Out::MoveVehicle { x: p.x, y: p.y, z: p.z, y_rot, x_rot, on_ground: e.on_ground }
    }

}

#[allow(dead_code)]
const _: i32 = pose::STANDING;
