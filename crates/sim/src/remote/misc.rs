//! Sim side of `crates/client/src/entities/remote/misc.rs`: the client ticks of `FireworkRocketEntity`
//! (not attached), `EyeOfEnder`, `FishingHook` and `ExperienceOrb`.
//!
//! The bodies are [`Body::Remote`] (see [`crate::remote`]); the client glue does the
//! `ClientLevel.tickNonPassenger` bookkeeping, the below-world check, the interpolation, the
//! owner and candidate lookups and the per-entity state, and passes them in.

use golem_math::{mth, BlockPos, Vec3, AABB};

use crate::player::{Body, BubbleRule, LocalPlayer, MoverType, RemoteTraits};
use crate::world::{FluidKind, World};
use crate::fluid::fluid_height;

impl RemoteTraits {
    /// `FireworkRocketEntity`: `Projectile` leaves gravity at 0 and air drag at 0.98F;
    /// `Projectile.getMoveSimulationType()` is `SERVER_AND_CLIENT` in 26.3 (the sim gates that flag by version).
    pub const FIREWORK_ROCKET: RemoteTraits = RemoteTraits {
        gravity: 0.0,
        air_drag: 0.98,
        server_and_client: true,
        falling_block: false,
        pushed_by_fluid: true,
        bubble: BubbleRule::Projectile,
    };
    /// `EyeOfEnder`: `Entity` defaults (`AUTHORITATIVE_SIDE`, no gravity, drag 0.98F).
    pub const EYE_OF_ENDER: RemoteTraits = RemoteTraits {
        gravity: 0.0,
        air_drag: 0.98,
        server_and_client: false,
        falling_block: false,
        pushed_by_fluid: true,
        bubble: BubbleRule::Entity,
    };
    /// `FishingHook`: `Projectile` (drag 0.98F; gravity 0.03 is applied in its own tick);
    /// `SERVER_AND_CLIENT` in 26.3.
    pub const FISHING_HOOK: RemoteTraits = RemoteTraits {
        gravity: 0.0,
        air_drag: 0.98,
        server_and_client: true,
        falling_block: false,
        pushed_by_fluid: true,
        bubble: BubbleRule::Projectile,
    };
    /// `ExperienceOrb`: `getDefaultGravity()` 0.03, `getAirDrag()` 0.98F, `SERVER_AND_CLIENT` in 26.3.
    pub const EXPERIENCE_ORB: RemoteTraits = RemoteTraits {
        gravity: 0.03,
        air_drag: 0.98,
        server_and_client: true,
        falling_block: false,
        pushed_by_fluid: true,
        bubble: BubbleRule::Entity,
    };
}

/// `net.minecraft.util.RandomSource` as `RandomSource.create(seed)` builds it: the 48-bit
/// `LegacyRandomSource` (java.util.Random's generator with Mojang's seed scrambling).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LegacyRandom {
    seed: u64,
}

const MASK_48: u64 = (1 << 48) - 1;
const MULTIPLIER: u64 = 0x5_DEEC_E66D;

impl LegacyRandom {
    /// `LegacyRandomSource(seed)`
    pub fn new(seed: i64) -> LegacyRandom {
        let mut r = LegacyRandom::default();
        r.set_seed(seed);
        r
    }

    /// `LegacyRandomSource.setSeed(seed)`
    pub fn set_seed(&mut self, seed: i64) {
        self.seed = (seed as u64 ^ MULTIPLIER) & MASK_48;
    }

    /// `LegacyRandomSource.next(bits)`
    fn next(&mut self, bits: u32) -> i32 {
        self.seed = (self.seed.wrapping_mul(MULTIPLIER).wrapping_add(11)) & MASK_48;
        (self.seed >> (48 - bits)) as i32
    }

    /// `BitRandomSource.nextFloat()`: `next(24) * 5.9604645E-8F`
    pub fn next_float(&mut self) -> f32 {
        self.next(24) as f32 * 5.9604645E-8f32
    }
}

/// `Mth.nextFloat(random, min, max)`
pub fn mth_next_float(r: &mut LegacyRandom, min: f32, max: f32) -> f32 {
    if min >= max {
        min
    } else {
        r.next_float() * (max - min) + min
    }
}

/// `Projectile.hitTargetOrDeflectSelf`'s input: `ProjectileUtil.getHitResultOnMoveVector`'s sweep
/// over the candidates (the entities `matching` accepts, by bounding box, in level order), with
/// `clip` the block clip (`ClipContext.Block.COLLIDER`, `Fluid.NONE`) and `margin` the
/// `computeMargin(source)` of the source.
pub struct Sweep<'a, C> {
    pub candidates: &'a [AABB],
    pub margin: f32,
    pub clip: C,
}

/// What [`Sweep`] found nearest along the move.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SweepHit {
    Miss,
    /// A block of the level (`BlockHitResult`).
    Block { pos: BlockPos, location: Vec3 },
    /// One of the candidates (`EntityHitResult`): on the client a rocket or a hook does nothing
    /// to itself for it, except deflectors, which are not modelled (see the client file).
    Entity,
}

impl LocalPlayer {
    /// `ProjectileUtil.getHitResultOnMoveVector` for a source at `from` moving `delta` with box
    /// `source_bb`: the block clip, then the candidates within `(source_bb.expandTowards(delta)).inflate(1)`.
    pub(crate) fn sweep_hit<C: Fn(Vec3, Vec3) -> Option<(BlockPos, Vec3)>>(&self, from: Vec3, delta: Vec3, source_bb: AABB, sweep: &Sweep<'_, C>) -> SweepHit {
        let mut to = from.add_vec(delta);
        let mut hit = SweepHit::Miss;
        if let Some((pos, location)) = (sweep.clip)(from, to) {
            to = location;
            hit = SweepHit::Block { pos, location };
        }
        // getEntityHitResult(level, source, from, to, bb.expandTowards(delta).inflate(1.0), matching, margin)
        let area = source_bb.expand_towards_vec(delta).inflate1(1.0);
        let margin = sweep.margin as f64;
        let mut nearest = f64::MAX;
        let mut entity = false;
        for bb in sweep.candidates {
            if !bb.intersects(&area) {
                continue;
            }
            if let Some(location) = bb.inflate1(margin).clip(from, to) {
                let dd = from.distance_to_sqr(location);
                if dd < nearest {
                    nearest = dd;
                    entity = true;
                }
            }
        }
        if entity {
            SweepHit::Entity
        } else {
            hit
        }
    }

    /// `FireworkRocketEntity.tick()` for a rocket that is not attached to an entity (the attached
    /// branch is `tick.rs`'s `firework_tick`). `shot_at_angle`: `DATA_SHOT_AT_ANGLE`.
    pub fn firework_rocket_tick<W: World, C: Fn(Vec3, Vec3) -> Option<(BlockPos, Vec3)>>(&mut self, w: &W, shot_at_angle: bool, sweep: Sweep<'_, C>) {
        debug_assert!(self.body == Body::Remote);
        // super.tick(): Projectile.tick() (gameEvent, checkLeftOwner, done by the glue) -> Entity.tick() -> baseTick()
        self.entity_base_tick(w);
        if !shot_at_angle {
            // horizontalAcceleration = horizontalCollision ? 1.0 : 1.15; multiply(...).add(0.0, 0.04, 0.0)
            let horizontal = if self.horizontal_collision { 1.0 } else { 1.15 };
            let m = self.get_delta_movement();
            self.set_delta_movement(m.multiply(horizontal, 1.0, horizontal).add(0.0, 0.04, 0.0));
        }
        let movement = self.get_delta_movement();
        // hitResult = getHitResultOnMoveVector(this, canHitEntity), before the move
        let hit = self.sweep_hit(self.position, movement, self.get_bounding_box(), &sweep);
        // move(MoverType.SELF, movement); applyEffectsFromBlocks(); setDeltaMovement(movement)
        self.entity_move(w, MoverType::SelfMove, movement);
        self.apply_effects_from_blocks(w);
        self.set_delta_movement(movement);
        // hitTargetOrDeflectSelf -> onHitBlock: getBlockState(pos).entityInside(level, pos, this, NOOP, true)
        if let SweepHit::Block { pos, .. } = hit {
            let props = w.props(w.block_state(pos));
            let mut freeze = false;
            self.entity_inside(w, props, pos, true, &mut freeze);
        }
        // updateRotation(); life++ (the server explodes at the lifetime; the client's sound and
        // particles change nothing the entity holds)
        self.update_projectile_rotation();
    }

    /// `Projectile.updateRotation()`: `lerpRotation` towards the movement's angles, 0.2 per tick.
    fn update_projectile_rotation(&mut self) {
        let m = self.get_delta_movement();
        let sd = m.horizontal_distance();
        // `Mth.atan2(..) * 180.0F / (float)Math.PI` as the JIT computes it: a multiply by 57.2957763671875F
        let x_rot = lerp_rotation(self.x_rot_o, (mth::atan2(m.y, sd) * 57.2957763671875f32 as f64) as f32);
        self.set_x_rot(x_rot);
        let y_rot = lerp_rotation(self.y_rot_o, (mth::atan2(m.x, m.z) * 57.2957763671875f32 as f64) as f32);
        self.set_y_rot(y_rot);
    }

    /// `EyeOfEnder.tick()` on the client: `super.tick()` (Entity.baseTick), then `setPos(position +
    /// deltaMovement)`. The client's particles change nothing the entity holds.
    pub fn eye_of_ender_tick<W: World>(&mut self, w: &W) {
        debug_assert!(self.body == Body::Remote);
        self.entity_base_tick(w);
        let new_position = self.position.add_vec(self.get_delta_movement());
        self.set_pos_vec(new_position);
    }

    /// `FishingHook.tick()` on the client, after its interpolation and `Projectile.tick()`'s
    /// bookkeeping (the glue): `baseTick` has run, and the owner is a player (`getPlayerOwner()`).
    ///
    /// `env.hooked`: `hookedIn`, when there is one. `sync`: `syncronizedRandom`, seeded by the glue
    /// at the start of the tick. `bob`: the entity's own `random` (unseeded in vanilla).
    /// Returns whether the hook lives on, and whether the hooked entity was cleared (`setHookedEntity(null)`).
    ///
    /// Not modelled: the `shouldBounceOnWorldBorder` hit (a world-border block), deflecting entities
    /// hit by the sweep, and the open-water bookkeeping (`openWater`, `outOfWaterTime`), which
    /// changes no entity state.
    pub fn fishing_hook_tick<W: World, C: Fn(Vec3, Vec3) -> Option<(BlockPos, Vec3)>>(
        &mut self,
        w: &W,
        st: &mut FishingHookState,
        env: &HookEnv,
        sweep: Sweep<'_, C>,
        sync: &mut LegacyRandom,
        bob: &mut LegacyRandom,
    ) -> HookOutcome {
        debug_assert!(self.body == Body::Remote);
        let mut out = HookOutcome { alive: true, hooked_cleared: false };
        // if (onGround()) { life++; if (life >= 1200) discard; } else life = 0
        if self.on_ground {
            st.life += 1;
            if st.life >= 1200 {
                out.alive = false;
                return out;
            }
        } else {
            st.life = 0;
        }
        let block_pos = BlockPos::containing_vec(self.position);
        let fluid = w.fluid_state(block_pos);
        let mut liquid_height = 0.0f32;
        if fluid.kind == FluidKind::Water {
            liquid_height = fluid_height(w, fluid, block_pos);
        }
        let is_in_water = liquid_height > 0.0;
        match st.phase {
            HookPhase::Flying => {
                if env.hooked.is_some() {
                    // hookedIn != null: stop, HOOKED_IN_ENTITY
                    self.set_delta_movement(Vec3::ZERO);
                    st.phase = HookPhase::HookedInEntity;
                    return out;
                }
                if is_in_water {
                    // multiply(0.3, 0.2, 0.3); BOBBING
                    let m = self.get_delta_movement();
                    self.set_delta_movement(m.multiply(0.3, 0.2, 0.3));
                    st.phase = HookPhase::Bobbing;
                    return out;
                }
                // checkCollision(): hitTargetOrDeflectSelf; onHitBlock normalizes the move to the hit distance
                let from = self.position;
                let delta = self.get_delta_movement();
                if let SweepHit::Block { location, .. } = self.sweep_hit(from, delta, self.get_bounding_box(), &sweep) {
                    // HitResult.distanceTo(Entity) returns the squared distance (no sqrt)
                    let distance = location.distance_to_sqr(from);
                    let m = self.get_delta_movement();
                    self.set_delta_movement(m.normalize().scale(distance));
                }
            }
            HookPhase::HookedInEntity => {
                if let Some(target) = env.hooked {
                    if target.valid {
                        // setPos(hookedIn.getX(), hookedIn.getY(0.8), hookedIn.getZ())
                        self.set_pos_vec(target.set_pos);
                    } else {
                        // setHookedEntity(null); FLYING
                        st.phase = HookPhase::Flying;
                        out.hooked_cleared = true;
                    }
                }
                return out;
            }
            HookPhase::Bobbing => {
                let movement = self.get_delta_movement();
                let mut force = self.position.y + movement.y - block_pos.y as f64 - liquid_height as f64;
                if force.abs() < 0.01 {
                    force += java_signum(force) * 0.1;
                }
                // setDeltaMovement(x * 0.9, y - force * random.nextFloat() * 0.2, z * 0.9)
                let r = bob.next_float() as f64;
                self.set_delta_movement(Vec3::new(movement.x * 0.9, movement.y - force * r * 0.2, movement.z * 0.9));
                if is_in_water && env.biting {
                    // add(0.0, -0.1 * syncronizedRandom.nextFloat() * syncronizedRandom.nextFloat(), 0.0)
                    let a = sync.next_float() as f64;
                    let b = sync.next_float() as f64;
                    let m = self.get_delta_movement();
                    self.set_delta_movement(m.add(0.0, -0.1 * a * b, 0.0));
                }
            }
        }
        // if (!fluidState.is(WATER) && !onGround() && hookedIn == null) add(0, -getDefaultGravity()/-0.03, 0)
        if fluid.kind != FluidKind::Water && !self.on_ground && env.hooked.is_none() {
            let gravity = if self.ver >= golem_math::Ver::V26_3 { -(0.03f32 as f64) } else { -0.03 };
            let m = self.get_delta_movement();
            self.set_delta_movement(m.add(0.0, gravity, 0.0));
        }
        // move(SELF, deltaMovement); applyEffectsFromBlocks(); updateRotation()
        let movement = self.get_delta_movement();
        self.entity_move(w, MoverType::SelfMove, movement);
        self.apply_effects_from_blocks(w);
        self.update_projectile_rotation();
        // if (FLYING && (onGround() || horizontalCollision)) setDeltaMovement(ZERO)
        if st.phase == HookPhase::Flying && (self.on_ground || self.horizontal_collision) {
            self.set_delta_movement(Vec3::ZERO);
        }
        // setDeltaMovement(getDeltaMovement().scale(0.92)); reapplyPosition()
        let m = self.get_delta_movement();
        self.set_delta_movement(m.scale(0.92));
        self.reapply_position();
        out
    }

    /// `ExperienceOrb.tick()` on the client, after its interpolation and its first tick (the glue).
    /// `follow`: the point `followNearbyPlayer` moves towards (`player.getX()`, `player.getY() +
    /// player.getEyeHeight() / 2.0`, `player.getZ()`) while the orb follows a player. `expired`:
    /// `age >= 6000` after the increment. Returns false when the orb is discarded.
    ///
    /// Not ported: the lava branch (the orb's velocity there is client `random`, which vanilla does
    /// not seed).
    pub fn experience_orb_tick<W: World>(&mut self, w: &W, follow: Option<Vec3>, expired: bool) -> bool {
        debug_assert!(self.body == Body::Remote);
        // super.tick(): Entity.baseTick()
        self.entity_base_tick(w);
        let bb = self.get_bounding_box();
        let colliding = !self.no_collision(w, &bb);
        if self.is_eye_in_water() {
            self.set_underwater_movement();
        } else if !colliding {
            self.apply_gravity();
        }
        if let Some(target) = follow {
            self.follow_nearby_player(target);
        }
        let fall_speed = self.get_delta_movement().y;
        let movement = self.get_delta_movement();
        self.entity_move(w, MoverType::SelfMove, movement);
        self.apply_effects_from_blocks(w);
        // float friction = getAirDrag(); if onGround: friction *= blockFriction (getOnPos(0.999999F))
        let mut friction = 0.98f32;
        if self.on_ground {
            let below = self.get_on_pos(w, 0.999999f32);
            friction *= w.props(w.block_state(below)).friction;
        }
        self.set_delta_movement(self.get_delta_movement().scale(friction as f64));
        if self.vertical_collision_below && fall_speed < -self.get_gravity() {
            let m = self.get_delta_movement();
            self.set_delta_movement(Vec3::new(m.x, -fall_speed * 0.4, m.z));
        }
        !expired
    }

    /// `ExperienceOrb.setUnderwaterMovement()`
    fn set_underwater_movement(&mut self) {
        let m = self.get_delta_movement();
        self.set_delta_movement(Vec3::new(m.x * 0.99f32 as f64, (m.y + 5.0E-4f32 as f64).min(0.06f32 as f64), m.z * 0.99f32 as f64));
    }

    /// `ExperienceOrb.followNearbyPlayer()` once a player is being followed.
    fn follow_nearby_player(&mut self, target: Vec3) {
        let p = self.position;
        let delta = Vec3::new(target.x - p.x, target.y - p.y, target.z - p.z);
        let length = delta.length_sqr();
        let power = 1.0 - length.sqrt() / 8.0;
        let add = delta.normalize().scale(power * power * 0.1);
        self.set_delta_movement(self.get_delta_movement().add_vec(add));
    }
}

/// `Math.signum(double)`: 0 for 0 (Rust's `f64::signum` gives 1 there).
fn java_signum(v: f64) -> f64 {
    if v > 0.0 {
        1.0
    } else if v < 0.0 {
        -1.0
    } else {
        0.0
    }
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

/// `FishingHook.HookState` (`currentState`) of the client.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HookPhase {
    #[default]
    Flying,
    HookedInEntity,
    Bobbing,
}

/// The client state of a hook that the sim's tick changes: `currentState` and `life`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FishingHookState {
    pub phase: HookPhase,
    pub life: i32,
}

/// `hookedIn` as the tick sees it: `setPos` target (`getX(), getY(0.8), getZ()` of the entity) and
/// whether it can still be interacted with (`!isRemoved() && canInteractWithLevel()`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HookTarget {
    pub set_pos: Vec3,
    pub valid: bool,
}

/// What the hook's tick reads from its synched data and the level.
#[derive(Clone, Copy, Debug)]
pub struct HookEnv {
    /// `biting` (synched `DATA_BITING`)
    pub biting: bool,
    /// `hookedIn`, when there is one
    pub hooked: Option<HookTarget>,
}

/// What the hook's tick reports back to the glue.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HookOutcome {
    pub alive: bool,
    pub hooked_cleared: bool,
}
