//! Sim side of `crates/client/src/entities/remote/hurting.rs`: `AbstractHurtingProjectile` and subclasses: `LargeFireball`, `SmallFireball`, `DragonFireball`, `WitherSkull`, `WindCharge`, `BreezeWindCharge` (`AbstractWindCharge`), and `ShulkerBullet`.
//!
//! What the client does with these (1.26.1 to 26.3, identical in the classes and in
//! `ProjectileUtil` / `Projectile.hitTargetOrDeflectSelf` for the paths used here):
//! * `AbstractHurtingProjectile.tick()`: `applyInertia()` (water or air inertia), the hit scan of
//!   `ProjectileUtil.getHitResultOnMoveVector` along the move vector, `rotateTowardsMovement(0.2)`,
//!   `setPos` to the hit point (or the end of the move), `applyEffectsFromBlocks()`, then
//!   `Entity.baseTick()` (fluid pushing). The client never discards these: every `onHit` that
//!   discards is guarded by `!level().isClientSide()`, so the entity flies on past a wall until
//!   the server removes it.
//! * `ShulkerBullet.tick()`: `Entity.tick()`, the constant delta moved by `setPos`, block effects
//!   (`isAffectedByBlocks()` is `!isRemoved()`, so `noPhysics` does not stop them), then
//!   `rotateTowardsMovement(0.5)`. Gravity and the hit test run on the server only.
//! * `AbstractWindCharge.makeBoundingBox`: the box is `dimensions.width / 2` wide and starts 0.15
//!   below the position.
//!
//! Not modelled: the hit entity's deflection (`Entity.deflection`, the `DEFLECTS_PROJECTILES`
//! breeze, whose `REVERSE` deflection draws from the entity's unseeded random) and the redirect of
//! a hit `REDIRECTABLE_PROJECTILE` (fireballs and wind charges, `AIM_DEFLECT` on the other
//! projectile); the owner's same-vehicle exception of `canHitEntity` (no owner is known to the
//! client at the time of the hit, see the client file). The hit position itself is exact.

use golem_math::{mth, BlockHitResult, Vec3, AABB};

use crate::clip;
use crate::collision::{self, CollisionCtx};
use crate::player::{Body, Dimensions, LocalPlayer, RemoteTraits};
use crate::world::{World, WorldBorder};

impl RemoteTraits {
    /// The hurting projectiles: `Entity.getDefaultGravity()` is 0 for them (the client applies no
    /// gravity: `tick()` does not call `applyGravity`), and the air drag is not used.
    pub const HURTING: RemoteTraits = RemoteTraits { gravity: 0.0, air_drag: 0.98, server_and_client: true, falling_block: false, pushed_by_fluid: true, bubble: crate::player::BubbleRule::Projectile };
    /// `ShulkerBullet.getDefaultGravity()` (applied by the server only).
    pub const SHULKER_BULLET: RemoteTraits = RemoteTraits { gravity: 0.04, air_drag: 0.98, server_and_client: true, falling_block: false, pushed_by_fluid: true, bubble: crate::player::BubbleRule::Projectile };
}

/// What the projectile's class sets for the client's flight: `accelerationPower` (a field that is
/// not synched: 0.1, or 0.0 for the wind charges' constructors), `getInertia()` and
/// `getLiquidInertia()` (the wind charge's liquid inertia is its air inertia), and whether its box
/// is the wind charge box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HurtingTraits {
    pub acceleration_power: f64,
    pub inertia: f32,
    pub liquid_inertia: f32,
    pub wind_charge: bool,
}

/// `AbstractWindCharge.makeBoundingBox(position)` for a wind charge of the given type dimensions.
pub fn wind_charge_bounding_box(dims: &Dimensions, position: Vec3) -> AABB {
    let width: f32 = dims.width / 2.0;
    let height: f32 = dims.height;
    let offset: f32 = 0.15;
    AABB::new(
        position.x - width as f64,
        position.y - offset as f64,
        position.z - width as f64,
        position.x + width as f64,
        position.y - offset as f64 + height as f64,
        position.z + width as f64,
    )
}

/// `(float)(Mth.atan2(y, x) * 57.2957763671875)`: the jar multiplies by the float constant
/// `180.0F / (float)Math.PI` (the decompiled source reads `* 180.0F / (float)Math.PI`, but the
/// bytecode is one `dmul` by that constant), which is why a horizontal move gives -2^-17 here.
fn degrees(atan2: f64) -> f32 {
    (atan2 * (180.0f32 / std::f32::consts::PI) as f64) as f32
}

/// `ProjectileUtil.computeMargin(source)`: `Math.max(0.0F, Math.min(0.3F, (tickCount - 2) / 20.0F))`.
fn compute_margin(tick_count: i32) -> f32 {
    0.0f32.max(0.3f32.min((tick_count - 2) as f32 / 20.0))
}

/// `Level.clip(new ClipContext(from, to, Block.COLLIDER, Fluid.NONE, entity))`: the first block
/// whose collision shape (for the entity's context, moved by the state's offset) the ray hits.
/// The shape is clipped block-local, as `VoxelShape.clip(from, to, pos)` does (`clip` moves the
/// boxes by `pos` itself: a shape already moved there would be moved twice). APPROX:
/// `clipWithInteractionOverride` (the interaction shape) is not modelled.
fn clip_collider<W: World>(w: &W, ctx: &CollisionCtx, from: Vec3, to: Vec3) -> Option<BlockHitResult> {
    clip::traverse_blocks(from, to, |pos| {
        let state = w.block_state(pos);
        let props = w.props(state);
        let shape = collision::context_collision_shape(w, ctx, state, props, pos);
        let offset = props.offset.evaluate(pos);
        let local = if offset.x != 0.0 || offset.y != 0.0 || offset.z != 0.0 { shape.moved_by(offset.x, offset.y, offset.z) } else { shape.view() };
        local.clip(from, to, pos)
    })
}

/// `WorldBorder.clampVec3ToBound(position)`
fn clamp_to_border(border: &WorldBorder, p: Vec3) -> Vec3 {
    let max_x = border.max_x - 1.0E-5f32 as f64;
    let max_z = border.max_z - 1.0E-5f32 as f64;
    Vec3::new(mth::clamp(p.x, border.min_x, max_x), p.y, mth::clamp(p.z, border.min_z, max_z))
}

/// `ProjectileUtil.getEntityHitResult(level, source, from, to, area, matching, margin)`: the
/// nearest point where the ray enters a candidate's box inflated by the margin. `hit_boxes` gives
/// the candidates (the entities that intersect `area` and pass `canHitEntity`), in level order.
fn entity_hit_location(from: Vec3, to: Vec3, area: &AABB, margin: f32, hit_boxes: &dyn Fn(&AABB, &mut Vec<AABB>)) -> Option<Vec3> {
    let mut boxes = Vec::new();
    hit_boxes(area, &mut boxes);
    let mut nearest = f64::MAX;
    let mut location = None;
    for bb in boxes {
        if let Some(p) = bb.inflate1(margin as f64).clip(from, to) {
            let dd = from.distance_to_sqr(p);
            if dd < nearest {
                nearest = dd;
                location = Some(p);
            }
        }
    }
    location
}

impl LocalPlayer {
    /// `AbstractHurtingProjectile.tick()` on the client (the `tick()` of `AbstractWindCharge` and
    /// `WindCharge` adds only the deflection timer, which is not state the client observes).
    /// `hit_boxes(area, out)` appends the boxes of the entities that intersect `area` and pass
    /// `canHitEntity` (`Entity.canBeHitByProjectile`, not `noPhysics`, not another wind charge or an
    /// end crystal), in level order. Returns nothing: the hit point is where the entity stops.
    pub fn hurting_projectile_tick<W: World>(
        &mut self,
        w: &W,
        t: HurtingTraits,
        left_owner: bool,
        owner_boxes: Option<&dyn Fn(&mut Vec<AABB>)>,
        hit_boxes: &dyn Fn(&AABB, &mut Vec<AABB>),
    ) -> bool {
        debug_assert!(self.body == Body::Remote);
        self.set_hurting_bounding_box(t.wind_charge);
        // applyInertia(): movement.add(movement.normalize().scale(accelerationPower)).scale(inertia)
        let movement = self.get_delta_movement();
        let inertia = if self.is_in_water() { t.liquid_inertia } else { t.inertia };
        let accelerated = movement.add_vec(movement.normalize().scale(t.acceleration_power));
        self.set_delta_movement(accelerated.scale(inertia as f64));
        // hitResult = ProjectileUtil.getHitResultOnMoveVector(this, canHitEntity, COLLIDER)
        let delta = self.get_delta_movement();
        let from = self.position;
        let hit = self.hit_on_move_vector(w, from, delta, hit_boxes);
        // ProjectileUtil.rotateTowardsMovement(this, 0.2F)
        self.rotate_towards_movement(0.2);
        // setPos(newPosition); applyEffectsFromBlocks()
        let new_position = hit.unwrap_or(from.add_vec(delta));
        self.set_pos_vec(new_position);
        self.set_hurting_bounding_box(t.wind_charge);
        self.apply_effects_from_blocks(w);
        // super.tick(): Projectile.tick() -> checkLeftOwner() (once a tick, after the block effects)
        // -> Entity.tick() -> baseTick()
        let left_owner = left_owner || self.is_outside_owner_collision_range(owner_boxes);
        self.entity_base_tick(w);
        // shouldBurn(): igniteForSeconds (no motion). hitTargetOrDeflectSelf(hitResult): on the
        // client it only deflects (not modelled) and calls onHit, whose entity effects are all
        // guarded by !isClientSide (discard, explosions, damage).
        left_owner
    }

    /// `Projectile.isOutsideOwnerCollisionRange()`: no owner entity, or none of the owner's root
    /// vehicle's pickable entities (self and passengers, `owner_boxes`) intersects the box moved by
    /// the delta (inflated by 1).
    fn is_outside_owner_collision_range(&self, owner_boxes: Option<&dyn Fn(&mut Vec<AABB>)>) -> bool {
        let Some(owner_boxes) = owner_boxes else { return true };
        let d = self.get_delta_movement();
        let aabb = self.get_bounding_box().expand_towards(d.x, d.y, d.z).inflate1(1.0);
        let mut boxes = Vec::new();
        owner_boxes(&mut boxes);
        !boxes.iter().any(|b| aabb.intersects(b))
    }

    /// `ShulkerBullet.tick()` on the client.
    pub fn shulker_bullet_tick<W: World>(&mut self, w: &W) {
        debug_assert!(self.body == Body::Remote);
        // the constructor's noPhysics
        self.no_physics = true;
        // super.tick(): Projectile.tick() -> Entity.tick() -> baseTick()
        self.entity_base_tick(w);
        // movement = getDeltaMovement(); setPos(position().add(movement)); no hit scan on the client
        let movement = self.get_delta_movement();
        let next = self.position.add_vec(movement);
        self.set_pos_vec(next);
        // applyEffectsFromBlocks(): ShulkerBullet.isAffectedByBlocks() is !isRemoved(), so the
        // block effects run although noPhysics is set (move() is not run, and nothing else reads
        // noPhysics here)
        self.no_physics = false;
        self.apply_effects_from_blocks(w);
        self.no_physics = true;
        // rotateTowardsMovement(this, 0.5F); the END_ROD particle is not state
        self.rotate_towards_movement(0.5);
    }

    /// `ProjectileUtil.getHitResultOnMoveVector`: the hit location, `None` for a miss. The block
    /// hit (with the world border) comes first, and the entity hit replaces it when there is one.
    fn hit_on_move_vector<W: World>(&self, w: &W, from: Vec3, delta: Vec3, hit_boxes: &dyn Fn(&AABB, &mut Vec<AABB>)) -> Option<Vec3> {
        let to = from.add_vec(delta);
        let block = self.clip_including_border(w, from, to);
        let to = block.unwrap_or(to);
        let area = self.get_bounding_box().expand_towards(delta.x, delta.y, delta.z).inflate1(1.0);
        let margin = compute_margin(self.tick_count);
        entity_hit_location(from, to, &area, margin, hit_boxes).or(block)
    }

    /// `Level.clipIncludingBorder(new ClipContext(from, to, COLLIDER, NONE, this))`: the location
    /// of the block hit (`None` for a miss). A ray that starts inside the world border and ends
    /// outside it stops at the border.
    fn clip_including_border<W: World>(&self, w: &W, from: Vec3, to: Vec3) -> Option<Vec3> {
        let ctx = self.collision_ctx();
        let hit = clip_collider(w, &ctx, from, to).map(|h| h.location);
        let location = hit.unwrap_or(to);
        let border = w.world_border();
        if border.is_within_bounds(from.x, from.z, 0.0) && !border.is_within_bounds(location.x, location.z, 0.0) {
            return Some(clamp_to_border(border, location));
        }
        hit
    }

    /// `Entity.setBoundingBox(makeBoundingBox(position))` after a `setPos` of a wind charge; other
    /// classes keep the generic box.
    fn set_hurting_bounding_box(&mut self, wind_charge: bool) {
        if wind_charge {
            self.bb = wind_charge_bounding_box(&self.dimensions, self.position);
        }
    }

    /// `ProjectileUtil.rotateTowardsMovement(entity, rotationSpeed)`.
    fn rotate_towards_movement(&mut self, speed: f32) {
        let m = self.get_delta_movement();
        if m.length_sqr() == 0.0 {
            return;
        }
        let sd = m.horizontal_distance();
        // setYRot(atan2(z, x) + 90); setXRot(atan2(sd, y) - 90) (setXRot clamps to +-90)
        let y_rot = degrees(mth::atan2(m.z, m.x)) + 90.0;
        let x_rot = degrees(mth::atan2(sd, m.y)) - 90.0;
        self.set_y_rot(y_rot);
        self.set_x_rot(x_rot);
        while self.x_rot - self.x_rot_o < -180.0 {
            self.x_rot_o -= 360.0;
        }
        while self.x_rot - self.x_rot_o >= 180.0 {
            self.x_rot_o += 360.0;
        }
        while self.y_rot - self.y_rot_o < -180.0 {
            self.y_rot_o -= 360.0;
        }
        while self.y_rot - self.y_rot_o >= 180.0 {
            self.y_rot_o += 360.0;
        }
        let x = mth::lerpf(speed, self.x_rot_o, self.x_rot);
        self.set_x_rot(x);
        let y = mth::lerpf(speed, self.y_rot_o, self.y_rot);
        self.set_y_rot(y);
    }
}
