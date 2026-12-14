//! Sim side of `crates/client/src/entities/remote/arrows.rs`: `AbstractArrow` and subclasses: `Arrow`, `SpectralArrow`, `ThrownTrident` (flight, sticking in blocks, `inGround`, shaking, trident return).
//!
//! The client tick of `ThrownTrident.tick()` (loyalty return) and `AbstractArrow.tick()` (26.1.2 /
//! 26.2 / 26.3 alike; `Projectile.tick()` and `Entity.tick()` in the else branch). Not ported, each
//! for a reason: entity hits (`findHitEntities`, `onHitEntity`: the client's `hurtOrSimulate` and
//! the deflection random), `checkLeftOwner` (only `canHitEntity` reads it), world-border hits
//! (`WorldBorder` deflection uses the level random). Client particles and sounds change nothing the
//! golden compares.

use crate::collision::{block_collision_shape, context_collision_shape};
use crate::player::{BubbleRule, Body, LocalPlayer, Movement, RemoteTraits};
use crate::world::{ShapeOffset, World};
use golem_math::{mth, BlockPos, Vec3, AABB};

impl RemoteTraits {
    /// `AbstractArrow.getDefaultGravity()` (0.05), `getAirDrag()` (0.99F). The water inertia is
    /// per class: [`LocalPlayer::arrow_tick`]'s argument. Bubble columns: [`BubbleRule::Projectile`]
    /// while flying, ignored in the ground (set per tick).
    pub const ARROW: RemoteTraits = RemoteTraits {
        gravity: 0.05,
        air_drag: 0.99,
        server_and_client: true,
        falling_block: false,
        pushed_by_fluid: true,
        bubble: BubbleRule::Projectile,
    };
}

/// `180.0F / (float) Math.PI` as the 26.2 bytecode has it (`ldc2_w 57.2957763671875d`).
const DEGREES_PER_RADIAN: f64 = 57.2957763671875;

/// `AbstractArrow.getWaterInertia()`
pub const ARROW_WATER_INERTIA: f32 = 0.6;
/// `ThrownTrident.getWaterInertia()`
pub const TRIDENT_WATER_INERTIA: f32 = 0.99;

/// The state of the arrow the client tick reads and writes: the synched `IN_GROUND`, the crit bit
/// of `ID_FLAGS` and `PIERCE_LEVEL`, and the client's own fields (`shakeTime`, `inGroundTime`,
/// `dealtDamage`, `clientSideReturnTridentTickCount`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct ArrowState {
    pub in_ground: bool,
    pub crit: bool,
    pub pierce: i8,
    pub shake_time: i32,
    pub in_ground_time: i32,
    pub dealt_damage: bool,
    pub return_ticks: i32,
}

/// The owner of a trident as the client sees it: `getOwner()` (None when unknown) with what the
/// loyalty return reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OwnerState {
    /// `isAlive()`
    pub alive: bool,
    /// `instanceof Player`
    pub is_player: bool,
    /// `getEyePosition()`
    pub eye: Vec3,
    /// `getBbWidth()`
    pub bb_width: f32,
}

/// The loyalty part of `ThrownTrident`: the loyalty level and the owner (None: no owner, no return).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TridentReturn {
    pub loyalty: i32,
    pub owner: Option<OwnerState>,
}

/// A `BlockHitResult` as the arrow uses it (a miss has the end point as its location).
#[derive(Clone, Copy, Debug)]
struct ArrowHit {
    location: Vec3,
    /// `Type.BLOCK`
    block: bool,
    world_border: bool,
}

/// `Projectile.lerpRotation(rotO, rot)`
fn lerp_rotation(mut rot_o: f32, rot: f32) -> f32 {
    while rot - rot_o < -180.0 {
        rot_o -= 360.0;
    }
    while rot - rot_o >= 180.0 {
        rot_o += 360.0;
    }
    mth::lerpf(0.2, rot_o, rot)
}

impl LocalPlayer {
    /// `ThrownTrident.tick()` and `AbstractArrow.tick()` on the client, for a non-living entity
    /// with `Body::Remote` and [`RemoteTraits::ARROW`]. `a` is the state before the tick (the caller
    /// has set `no_physics` from `ID_FLAGS`), `water_inertia` the class's `getWaterInertia()`,
    /// `trident` the loyalty part for a `ThrownTrident`. Returns false when the entity discards
    /// itself (the loyalty return, `checkBelowWorld`).
    pub fn arrow_tick<W: World>(&mut self, w: &W, a: &mut ArrowState, water_inertia: f32, trident: Option<TridentReturn>) -> bool {
        debug_assert!(self.body == Body::Remote);
        self.sync_arrow_rules(a);
        if let Some(t) = trident {
            // ThrownTrident.tick(): the dealt damage after more than 4 ticks in the ground
            if a.in_ground_time > 4 {
                a.dealt_damage = true;
            }
            if t.loyalty > 0 && (a.dealt_damage || self.no_physics) {
                if let Some(owner) = t.owner {
                    // isAcceptibleReturnOwner(): the client's owner is never a ServerPlayer
                    if !owner.alive {
                        return false;
                    }
                    if !owner.is_player && self.position.distance_to(owner.eye) < owner.bb_width as f64 + 1.0 {
                        return false;
                    }
                    // setNoPhysics(true): the field and the flag
                    self.no_physics = true;
                    let vec = owner.eye.subtract(self.position);
                    let loyalty = t.loyalty as f64;
                    // setPosRaw(getX(), getY() + vec.y * 0.015 * loyalty, getZ())
                    let (x, y, z) = (self.position.x, self.position.y + vec.y * 0.015 * loyalty, self.position.z);
                    self.set_pos_raw(x, y, z);
                    let accel = 0.05 * loyalty;
                    let m = self.get_delta_movement().scale(0.95);
                    self.set_delta_movement(m.add_vec(vec.normalize().scale(accel)));
                    // playSound(TRIDENT_RETURN) when the count is 0 (sound only)
                    a.return_ticks += 1;
                }
            }
        }
        // isNoPhysics() on the client: the field (set from the flag, or by the return above)
        let physics = !self.no_physics;
        // Vec3 movement = getDeltaMovement(): the movement before the tick's inertia and block hit
        let movement = self.get_delta_movement();
        let block_pos = BlockPos::containing_vec(self.position);
        let state = w.block_state(block_pos);
        let props = w.props(state);
        if !props.is_air() && physics {
            // blockState.getCollisionShape(level, blockPos): the empty context
            let shape = block_collision_shape(w, state, props, block_pos);
            if !shape.is_empty() {
                let p = self.position;
                let off = props.offset.evaluate(block_pos);
                let mut inside = false;
                shape.for_all_boxes(|x0, y0, z0, x1, y1, z1| {
                    // aabb.move(blockPos) of the shape moved by the block's offset
                    let (px, py, pz) = (block_pos.x as f64, block_pos.y as f64, block_pos.z as f64);
                    let bx = AABB::new(x0 + off.x + px, y0 + off.y + py, z0 + off.z + pz, x1 + off.x + px, y1 + off.y + py, z1 + off.z + pz);
                    if bx.contains(p) {
                        inside = true;
                    }
                });
                if inside {
                    self.set_delta_movement(Vec3::ZERO);
                    self.set_in_ground(a, true);
                }
            }
        }
        // shakeTime--
        if a.shake_time > 0 {
            a.shake_time -= 1;
        }
        // isInWaterOrRain() -> clearFire(): the client does not track fire ticks
        if a.in_ground && physics {
            // no Projectile.tick, so no baseTick; the client particles are not state
            a.in_ground_time += 1;
            if self.is_alive() {
                self.apply_effects_from_blocks(w);
            }
            return true;
        }
        // inGroundTime = 0; the client particles and the bubble splash are not state
        a.in_ground_time = 0;
        let original = self.position;
        if self.is_in_water() {
            // applyInertia(getWaterInertia())
            self.apply_inertia(water_inertia as f64);
        }
        // yRot: atan2(-x, -z) when physics is off, else atan2(x, z); xRot from the vertical and
        // horizontal parts. Both lerped with lerpRotation (xRot first). The degrees factor is the
        // constant `180.0F / (float) Math.PI` (folded in float: the bytecode multiplies by it).
        let y_rot_target = if !physics {
            (mth::atan2(-movement.x, -movement.z) * DEGREES_PER_RADIAN) as f32
        } else {
            (mth::atan2(movement.x, movement.z) * DEGREES_PER_RADIAN) as f32
        };
        let x_rot_target = (mth::atan2(movement.y, movement.horizontal_distance()) * DEGREES_PER_RADIAN) as f32;
        let x_rot = lerp_rotation(self.get_x_rot(), x_rot_target);
        self.set_x_rot(x_rot);
        let y_rot = lerp_rotation(self.get_y_rot(), y_rot_target);
        self.set_y_rot(y_rot);
        // checkLeftOwner(): not ported (canHitEntity only)
        if physics {
            let hit = arrow_clip_including_border(self, w, original, original.add_vec(movement));
            self.arrow_step_move_and_hit(w, a, hit);
        } else {
            let p = original.add_vec(movement);
            self.set_pos(p.x, p.y, p.z);
            self.apply_effects_from_blocks(w);
        }
        if !self.is_in_water() {
            // applyInertia(getAirDrag())
            let drag = self.get_air_drag();
            self.apply_inertia(drag as f64);
        }
        if physics && !a.in_ground {
            self.apply_gravity();
        }
        // Projectile.tick() -> Entity.tick() -> baseTick(), then checkBelowWorld()
        self.entity_base_tick(w);
        if self.position.y < (w.min_y() - 64) as f64 {
            return false;
        }
        true
    }

    /// `isPushedByFluid()` (`!isInGround()`) and the bubble rule (`AbstractArrow.onAboveBubbleColumn`
    /// / `onInsideBubbleColumn` do nothing in the ground), from the state.
    fn sync_arrow_rules(&mut self, a: &ArrowState) {
        self.remote.pushed_by_fluid = !a.in_ground;
        self.remote.bubble = if a.in_ground { BubbleRule::Ignore } else { BubbleRule::Projectile };
    }

    /// `setInGround(value)`: the synched value changes (`SynchedEntityData.set` notifies only on a
    /// change), and `AbstractArrow.onSyncedDataUpdated` starts the shake when it turns on.
    fn set_in_ground(&mut self, a: &mut ArrowState, value: bool) {
        if value != a.in_ground {
            a.in_ground = value;
            if value && !self.first_tick && a.shake_time <= 0 {
                a.shake_time = 7;
            }
        }
        self.sync_arrow_rules(a);
    }

    /// `Entity.setDeltaMovement(getDeltaMovement().scale(inertia))` (AbstractArrow.applyInertia)
    fn apply_inertia(&mut self, inertia: f64) {
        let m = self.get_delta_movement();
        self.set_delta_movement(m.scale(inertia));
    }

    /// `AbstractArrow.stepMoveAndHit(blockHitResult)` with no entity hits (the entity part is not
    /// ported): the position goes to the hit, the block effects run over the way, and a block hit
    /// is `hitTargetOrDeflectSelf` -> `onHit` -> `onHitBlock`.
    fn arrow_step_move_and_hit<W: World>(&mut self, w: &W, a: &mut ArrowState, hit: ArrowHit) {
        let initial = self.position;
        let next = hit.location;
        self.set_pos(next.x, next.y, next.z);
        // applyEffectsFromBlocks(initialPosition, nextLocation): a list of its own; the entity's
        // finalMovementsThisTick is left as it was
        let movements = vec![Movement { from: initial, to: next, axis_dependent_original_movement: None }];
        let saved = std::mem::replace(&mut self.final_movements_this_tick, movements);
        self.apply_effects_from_blocks_for_last_movements(w);
        self.final_movements_this_tick = saved;
        // portalProcess: no physical effect on the client
        if self.is_alive() && hit.block {
            if hit.world_border {
                // ProjectileDeflection.REVERSE draws from the level random: not reproducible
                return;
            }
            self.arrow_on_hit_block(a);
        }
    }

    /// `AbstractArrow.onHitBlock(hitResult)` (after `Projectile.hitTargetOrDeflectSelf`).
    fn arrow_on_hit_block(&mut self, a: &mut ArrowState) {
        let m = self.get_delta_movement();
        let offset_direction = Vec3::new(java_signum(m.x), java_signum(m.y), java_signum(m.z));
        let scaled = offset_direction.scale(0.05f32 as f64);
        let p = self.position.subtract(scaled);
        self.set_pos(p.x, p.y, p.z);
        self.set_delta_movement(Vec3::ZERO);
        // setInGround(true), setCritArrow(false), setPierceLevel(0); the sound and the
        // pierced-entity list are sound and server state
        self.set_in_ground(a, true);
        a.crit = false;
        a.pierce = 0;
    }
}

/// `Math.signum(double)`
fn java_signum(x: f64) -> f64 {
    golem_math::java::signum(x)
}

/// `Level.clipIncludingBorder(new ClipContext(from, to, COLLIDER, NONE, entity))` against the
/// block collision shapes in the entity's collision context (no fluids).
fn arrow_clip_including_border<W: World>(body: &LocalPlayer, w: &W, from: Vec3, to: Vec3) -> ArrowHit {
    let ctx = body.collision_ctx();
    let hit = crate::clip::traverse_blocks(from, to, |pos| {
        let state = w.block_state(pos);
        let props = w.props(state);
        let shape = context_collision_shape(w, &ctx, state, props, pos);
        if shape.is_empty() {
            return None;
        }
        let local = match props.offset {
            ShapeOffset::None => shape.view(),
            off => {
                let o = off.evaluate(pos);
                shape.moved_by(o.x, o.y, o.z)
            }
        };
        local.clip(from, to, pos)
    });
    let mut result = match hit {
        Some(h) => ArrowHit { location: h.location, block: true, world_border: false },
        None => ArrowHit { location: to, block: false, world_border: false },
    };
    // CollisionGetter.clipIncludingBorder: a ray leaving the border hits it
    let border = w.world_border();
    if border.is_within_bounds(from.x, from.z, 0.0) && !border.is_within_bounds(result.location.x, result.location.z, 0.0) {
        result.block = true;
        result.world_border = true;
    }
    result
}
