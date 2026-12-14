//! Sim side of `crates/client/src/entities/remote/throwables.rs`: `ThrowableProjectile` and subclasses: `Snowball`, `ThrownEgg`, `ThrownEnderpearl`, `ThrownExperienceBottle`, `ThrownSplashPotion` / `ThrownLingeringPotion` (`AbstractThrownPotion`), and `LlamaSpit`.
//!
//! What runs on the client: `applyGravity`, the inertia (0.8 in water, the air drag otherwise),
//! `ProjectileUtil.getHitResultOnMoveVector` (the collider clip of the move vector with the world
//! border, then the entities whose box, grown by the projectile's margin, the ray crosses), the
//! move to the hit location, the rotation lerp, `applyEffectsFromBlocks` and `Entity.baseTick`.
//! A hit does nothing else on the client (`onHit` only acts on the server: `discard()`, the
//! potion clouds, the ender pearl teleport, the experience orbs). The projectile never calls
//! `Entity.move`, so there is no collision, bounce or `onGround` change for these classes.
//!
//! Not ported (no golden case exercises them; they are client-side reactions of the target, not
//! of the projectile's flight): the deflection of a target that `deflects_projectiles`
//! (`ProjectileDeflection.REVERSE` with the client's random source), a hit on a
//! `redirectable_projectile` (`AIM_DEFLECT` on that projectile), the owner exception of
//! `canHitEntity` (the owner riding the target's vehicle), the bubble column effects of
//! projectiles (`Projectile.onInsideBubbleColumn` / `onAboveBubbleColumn`, which the player
//! handlers in `player/entity.rs` do not dispatch to), and the interaction shapes of cauldrons,
//! composters, hoppers and scaffolding in the move vector's clip.

use golem_math::{mth, BlockPos, Vec3, AABB};

use crate::clip;
use crate::collision;
use crate::player::{Body, LocalPlayer, RemoteTraits};
use crate::world::{ShapeOffset, World, WorldBorder};

impl RemoteTraits {
    /// `ThrowableProjectile` default gravity (0.03): `Snowball`, `ThrownEgg`, `ThrownEnderpearl`
    pub const THROWABLE: RemoteTraits = RemoteTraits { gravity: 0.03, air_drag: 0.99, server_and_client: true, falling_block: false, pushed_by_fluid: true, bubble: crate::player::BubbleRule::Projectile };
    /// `ThrownExperienceBottle.getDefaultGravity()`
    pub const EXPERIENCE_BOTTLE: RemoteTraits = RemoteTraits { gravity: 0.07, air_drag: 0.99, server_and_client: true, falling_block: false, pushed_by_fluid: true, bubble: crate::player::BubbleRule::Projectile };
    /// `AbstractThrownPotion.getDefaultGravity()`: `ThrownSplashPotion`, `ThrownLingeringPotion`
    pub const POTION: RemoteTraits = RemoteTraits { gravity: 0.05, air_drag: 0.99, server_and_client: true, falling_block: false, pushed_by_fluid: true, bubble: crate::player::BubbleRule::Projectile };
    /// `ThrownEnderpearl`: `ThrowableProjectile`'s gravity, but its bubble column handlers are
    /// `Entity`'s clamped ones (it overrides `onAboveBubbleColumn` / `onInsideBubbleColumn`)
    pub const ENDER_PEARL: RemoteTraits = RemoteTraits { gravity: 0.03, air_drag: 0.99, server_and_client: true, falling_block: false, pushed_by_fluid: true, bubble: crate::player::BubbleRule::Entity };
    /// `LlamaSpit.getDefaultGravity()`
    pub const LLAMA_SPIT: RemoteTraits = RemoteTraits { gravity: 0.06, air_drag: 0.99, server_and_client: true, falling_block: false, pushed_by_fluid: true, bubble: crate::player::BubbleRule::Projectile };
}

/// The entity side of a projectile's hit detection: `Level.getEntities(source, area, canHitEntity)`.
pub trait ProjectileWorld: World {
    /// Appends the boxes of the entities a projectile can hit (`canBeHitByProjectile()`, not the
    /// projectile itself, and `canHitEntity`'s owner rule: while `left_owner` is false the owner's
    /// vehicle group is not hit) that intersect `area`.
    fn projectile_target_boxes(&self, area: &AABB, left_owner: bool, out: &mut Vec<AABB>);

    /// `Projectile.isOutsideOwnerCollisionRange()` for the box `aabb`: true when there is no owner
    /// (or it is gone), or none of the owner's root vehicle group that `CAN_BE_PICKED` intersects `aabb`.
    fn owner_outside_range(&self, aabb: &AABB) -> bool;
}

/// The result of `ProjectileUtil.getHitResultOnMoveVector`: nothing, a block (or the world
/// border) at a location, or an entity at a location.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ProjectileHit {
    Miss,
    Block(Vec3),
    Entity(Vec3),
}

/// `ProjectileUtil.computeMargin(source)`: `max(0, min(0.3, (tickCount - 2) / 20))`.
fn compute_margin(tick_count: i32) -> f32 {
    let v = tick_count.wrapping_sub(2) as f32 / 20.0f32;
    let m = if v < 0.3f32 { v } else { 0.3f32 };
    if m > 0.0f32 {
        m
    } else {
        0.0f32
    }
}

/// `Projectile.lerpRotation(rotO, rot)`
fn lerp_rotation(mut rot_o: f32, rot: f32) -> f32 {
    while rot - rot_o < -180.0f32 {
        rot_o -= 360.0f32;
    }
    while rot - rot_o >= 180.0f32 {
        rot_o += 360.0f32;
    }
    mth::lerpf(0.2f32, rot_o, rot)
}

/// `(float)(Mth.atan2(a, b) * 57.2957763671875)`: javac folds `180.0F / (float)Math.PI` into one
/// double constant (`ldc2_w 57.2957763671875d; dmul; d2f` in `Projectile.updateRotation`, 26.1.2 to 26.3).
fn rot_degrees(a: f64, b: f64) -> f32 {
    (mth::atan2(a, b) * 57.2957763671875f64) as f32
}

impl LocalPlayer {
    /// `ProjectileUtil.getHitResultOnMoveVector(this, canHitEntity)` for a projectile whose box and
    /// delta movement are the body's. The clip ignores the interaction shapes (see the module docs).
    pub(crate) fn projectile_hit<W: ProjectileWorld>(&mut self, w: &W, left_owner: bool) -> ProjectileHit {
        let delta = self.get_delta_movement();
        let from = self.position;
        let margin = compute_margin(self.tick_count);
        // getHitResult: level.clipIncludingBorder(ClipContext(from, to, COLLIDER, NONE, source))
        let mut to = from.add_vec(delta);
        let mut hit = ProjectileHit::Miss;
        if let Some(location) = self.throwable_clip_including_border(w, from, to) {
            to = location;
            hit = ProjectileHit::Block(location);
        }
        // getEntityHitResult(level, source, from, to, bb.expandTowards(delta).inflate(1.0), matching, margin)
        let area = self.get_bounding_box().expand_towards(delta.x, delta.y, delta.z).inflate1(1.0);
        let mut boxes = Vec::new();
        w.projectile_target_boxes(&area, left_owner, &mut boxes);
        let mut nearest = f64::MAX;
        let mut entity = None;
        for bb in boxes {
            if let Some(location) = bb.inflate1(margin as f64).clip(from, to) {
                let dd = from.distance_to_sqr(location);
                if dd < nearest {
                    entity = Some(location);
                    nearest = dd;
                }
            }
        }
        match entity {
            Some(location) => ProjectileHit::Entity(location),
            None => hit,
        }
    }

    /// `Level.clipIncludingBorder`: the first collider the segment crosses, or the world border's
    /// clamp of the end when the segment leaves it. `None` is a miss (the end is the location).
    fn throwable_clip_including_border<W: ProjectileWorld>(&self, w: &W, from: Vec3, to: Vec3) -> Option<Vec3> {
        let hit = self.clip_collider(w, from, to);
        let end = hit.unwrap_or(to);
        let border: &WorldBorder = w.world_border();
        if border.is_within_bounds(from.x, from.z, 0.0) && !border.is_within_bounds(end.x, end.z, 0.0) {
            // WorldBorder.clampVec3ToBound: Mth.clamp(x, minX, maxX - 1.0E-5F)
            let max_x = border.max_x - (1.0E-5f32 as f64);
            let max_z = border.max_z - (1.0E-5f32 as f64);
            return Some(Vec3::new(mth::clamp(end.x, border.min_x, max_x), end.y, mth::clamp(end.z, border.min_z, max_z)));
        }
        hit
    }

    /// `BlockGetter.clip(ClipContext(from, to, Block.COLLIDER, Fluid.NONE, source))`: the first block
    /// whose context collision shape the segment hits (the fluid shape is empty).
    fn clip_collider<W: ProjectileWorld>(&self, w: &W, from: Vec3, to: Vec3) -> Option<Vec3> {
        let ctx = self.collision_ctx();
        clip::traverse_blocks(from, to, |pos: BlockPos| {
            let state = w.block_state(pos);
            let props = w.props(state);
            let shape = collision::context_collision_shape(w, &ctx, state, props, pos);
            // VoxelShape.clip(from, to, pos) takes the block-local shape (moved by the state's offset, if any)
            let hit = match props.offset {
                ShapeOffset::None => shape.clip(from, to, pos),
                off => {
                    let o = off.evaluate(pos);
                    shape.moved_by(o.x, o.y, o.z).clip(from, to, pos)
                }
            };
            hit.map(|h| h.location)
        })
    }

    /// `Projectile.checkLeftOwner()`: once the projectile's box (moved by its delta, grown by one
    /// block) has no pickable entity of the owner's vehicle group, the owner is left behind.
    fn check_left_owner<W: ProjectileWorld>(&self, w: &W, left_owner: &mut bool) {
        if !*left_owner {
            let d = self.get_delta_movement();
            let aabb = self.get_bounding_box().expand_towards(d.x, d.y, d.z).inflate1(1.0);
            *left_owner = w.owner_outside_range(&aabb);
        }
    }

    /// `ThrowableProjectile.handleFirstTickBubbleColumn()`: on the first tick every bubble column in
    /// the box gets `entityInside(..., isPrecise = true)`, in `BlockPos.betweenClosed` order (x first).
    fn first_tick_bubble_columns<W: ProjectileWorld>(&mut self, w: &W) {
        if !self.first_tick {
            return;
        }
        let bb = self.get_bounding_box();
        let (x0, y0, z0) = (mth::floor(bb.min_x), mth::floor(bb.min_y), mth::floor(bb.min_z));
        let (x1, y1, z1) = (mth::floor(bb.max_x), mth::floor(bb.max_y), mth::floor(bb.max_z));
        for z in z0..=z1 {
            for y in y0..=y1 {
                for x in x0..=x1 {
                    let pos = BlockPos::new(x, y, z);
                    let props = w.props(w.block_state(pos)).clone();
                    if matches!(props.kind, crate::world::BlockKind::BubbleColumn { .. }) {
                        let mut freeze = false;
                        self.entity_inside(w, &props, pos, true, &mut freeze);
                    }
                }
            }
        }
    }

    /// `Projectile.updateRotation()`
    fn throwable_update_rotation(&mut self) {
        let movement = self.get_delta_movement();
        let sd = movement.horizontal_distance();
        let x_rot = lerp_rotation(self.x_rot_o, rot_degrees(movement.y, sd));
        let y_rot = lerp_rotation(self.y_rot_o, rot_degrees(movement.x, movement.z));
        self.set_x_rot(x_rot);
        self.set_y_rot(y_rot);
    }

    /// `ThrowableProjectile.tick()` on the client, for the throwables and the potions. A hit moves
    /// the projectile to its location and nothing else changes on the client; the server discards
    /// it. `handleFirstTickBubbleColumn()` is not ported (see the module docs).
    pub fn throwable_tick<W: ProjectileWorld>(&mut self, w: &W, left_owner: &mut bool) {
        debug_assert!(self.body == Body::Remote);
        self.first_tick_bubble_columns(w);
        // applyGravity()
        self.apply_gravity();
        // applyInertia(): in water 0.8F, else getAirDrag() (0.99F); the bubble particles are not state
        let movement = self.get_delta_movement();
        let inertia = if self.is_in_water() { 0.8f32 } else { self.get_air_drag() };
        self.set_delta_movement(movement.scale(inertia as f64));
        // getHitResultOnMoveVector, then the move to its location (or the end of the move vector)
        let new_position = match self.projectile_hit(w, *left_owner) {
            ProjectileHit::Miss => self.position.add_vec(self.get_delta_movement()),
            ProjectileHit::Block(l) | ProjectileHit::Entity(l) => l,
        };
        self.set_pos_vec(new_position);
        // updateRotation(), applyEffectsFromBlocks()
        self.throwable_update_rotation();
        self.apply_effects_from_blocks(w);
        // Projectile.tick(): checkLeftOwner(), then super.tick() = Entity.tick() -> baseTick()
        self.check_left_owner(w, left_owner);
        self.entity_base_tick(w);
    }

    /// `LlamaSpit.tick()` on the client. Returns false when the spit discards itself: its box holds
    /// no air block, or it is in water.
    pub fn llama_spit_tick<W: ProjectileWorld>(&mut self, w: &W, left_owner: &mut bool) -> bool {
        debug_assert!(self.body == Body::Remote);
        // super.tick(): Projectile.tick() -> checkLeftOwner(), Entity.tick() -> baseTick()
        self.check_left_owner(w, left_owner);
        self.entity_base_tick(w);
        // hitTargetOrDeflectSelf(getHitResultOnMoveVector(...)): nothing happens on the client
        let movement = self.get_delta_movement();
        let _ = self.projectile_hit(w, *left_owner);
        let x = self.position.x + movement.x;
        let y = self.position.y + movement.y;
        let z = self.position.z + movement.z;
        self.throwable_update_rotation();
        // getBlockStates(bb).noneMatch(isAir): every block of the box is solid or liquid
        let bb = self.get_bounding_box();
        let (x0, y0, z0) = (mth::floor(bb.min_x), mth::floor(bb.min_y), mth::floor(bb.min_z));
        let (x1, y1, z1) = (mth::floor(bb.max_x), mth::floor(bb.max_y), mth::floor(bb.max_z));
        let mut any_air = false;
        'scan: for bx in x0..=x1 {
            for by in y0..=y1 {
                for bz in z0..=z1 {
                    if w.props(w.block_state(BlockPos::new(bx, by, bz))).is_air() {
                        any_air = true;
                        break 'scan;
                    }
                }
            }
        }
        if !any_air || self.is_in_water() {
            // discard()
            return false;
        }
        // setDeltaMovement(movement.scale(getAirDrag())); applyGravity(); setPos(x, y, z)
        let drag = self.get_air_drag() as f64;
        self.set_delta_movement(movement.scale(drag));
        self.apply_gravity();
        self.set_pos(x, y, z);
        true
    }
}
