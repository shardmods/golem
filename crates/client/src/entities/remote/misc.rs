//! Client ticks and box rules of: `FireworkRocketEntity` (not attached), `EyeOfEnder`, `FishingHook`, `ExperienceOrb`.
//!
//! Gate: `crates/client/golden/java/egolden/ticks/*Ticks.java` -> `crates/client/data/ticks/<ver>/`,
//! checked by `crates/client/src/entities/golden.rs`.
//!
//! Ported: `EyeOfEnder`, `FireworkRocketEntity` (not attached: the attached rocket stays with
//! `tick.rs`'s `firework_tick`), `FishingHook` and `ExperienceOrb`. The sim side is
//! `golem_sim::remote::misc`; this file supplies the level, the owner and the candidates it sweeps.
//!
//! Not ported, or not exact:
//! * FishingHook's BOBBING branch draws `random.nextFloat()` from the entity's own random, which
//!   vanilla does not seed: the bobbing ticks cannot be gated. Here they draw from a stream seeded
//!   from the UUID.
//! * Projectile hits on deflecting entities (`DEFLECTS_PROJECTILES`) and on redirectable projectiles
//!   are not modelled.
//! * The lava branch of the orb's tick (client `random`).

use super::super::entity::{Entity, H};
use super::super::kinds::Kind;
use super::super::{Ctx, State};
use crate::interact::pick::{clip_collider, Hit};
use crate::interact::world::Table;
use golem_math::{BlockPos, Vec3, AABB};
use golem_proto::cb::entity_data::EntityData;
use golem_sim::remote::misc::{mth_next_float, FishingHookState, HookEnv, HookOutcome, HookTarget, LegacyRandom, Sweep};
use golem_sim::RemoteTraits;

/// The class's `tick()` when this file ports it; false leaves the entity to the generic tick.
pub(super) fn tick(st: &mut State, cx: &mut Ctx, h: H) -> bool {
    let info = st.store.e(h).info;
    if info.is("EyeOfEnder") {
        eye_of_ender(st, cx, h);
        return true;
    }
    if info.is("FireworkRocketEntity") {
        return firework_rocket(st, cx, h);
    }
    if info.is("FishingHook") {
        fishing_hook(st, cx, h);
        return true;
    }
    if info.is("ExperienceOrb") {
        experience_orb(st, cx, h);
        return true;
    }
    false
}

/// `getDimensions(pose)` when this file's classes size themselves from their data.
pub(super) fn dimensions(_e: &Entity, _pose: i32) -> Option<golem_sim::player::Dimensions> {
    None
}

/// `makeBoundingBox(position)` overrides.
pub(super) fn make_bounding_box(_e: &Entity, _p: golem_math::Vec3) -> Option<golem_math::AABB> {
    None
}

/// `onSyncedDataUpdated(accessor)` of this file's classes (after the generic handling):
/// `FishingHook.onSyncedDataUpdated` (`hookedIn` from `DATA_HOOKED_ENTITY`; a biting hook drops at
/// `-0.4F * Mth.nextFloat(syncronizedRandom, 0.6F, 1.0F)`).
pub(super) fn on_synced_data_updated(st: &mut State, _cx: &mut Ctx, h: H, id: u8) {
    let info = st.store.e(h).info;
    if info.acc("FishingHook", "DATA_HOOKED_ENTITY") == Some(id) {
        let v = match st.store.e(h).data(id) {
            Some(EntityData::Int(v)) => *v,
            _ => 0,
        };
        // level.getEntity(id - 1): the entity's UUID, so the hook can find it again
        let hooked = if v > 0 { st.store.by_id(v - 1).map(|t| st.store.e(t).uuid) } else { None };
        st.store.e_mut(h).class_state.misc.hooked = hooked;
    }
    if info.acc("FishingHook", "DATA_BITING") == Some(id) {
        let biting = st.store.e(h).data_bool(id);
        if biting {
            let r = mth_next_float(&mut st.store.e_mut(h).class_state.misc.sync_random, 0.6, 1.0);
            let e = st.store.e_mut(h);
            let m = e.delta_movement;
            e.delta_movement = Vec3::new(m.x, (-0.4f32 * r) as f64, m.z);
        }
    }
}

/// Client animation of living classes after `LivingEntity.tick()` (box changes).
pub(super) fn after_living_tick(_st: &mut State, _cx: &mut Ctx, _h: H) {}

/// Client-side per-entity state this file's classes keep between ticks (fields of the Java entity
/// that are not synched data), stored on every [`Entity`] as `class_state.misc`.
#[derive(Clone, Debug, Default)]
pub struct ClassState {
    /// `ExperienceOrb.followingPlayer`
    pub following: Option<FollowedPlayer>,
    /// `Projectile.leftOwner` (`checkLeftOwner`, latched)
    pub left_owner: bool,
    /// `FishingHook.currentState` and `life`
    pub hook: FishingHookState,
    /// `FishingHook.hookedIn`, by UUID
    pub hooked: Option<u128>,
    /// `FishingHook.syncronizedRandom`, seeded at the start of every tick
    pub sync_random: LegacyRandom,
    /// The entity's own `random` (`RandomSource.create()`, unseeded in vanilla), seeded from the UUID
    pub bob_random: LegacyRandom,
    pub bob_seeded: bool,
}

/// A player an orb follows, by UUID, with the position and eye height it was last seen at.
#[derive(Clone, Copy, Debug)]
pub struct FollowedPlayer {
    pub uuid: u128,
    pub pos: Vec3,
    pub eye: f64,
}

/// `lerpMotion(movement)` overrides: true when handled (the generic one sets the delta).
pub(super) fn lerp_motion(_e: &mut Entity, _movement: golem_math::Vec3) -> bool {
    false
}

/// `onInterpolationStart(handler)` (26.3 `Entity.onInterpolationStart`; 26.2 the handler's
/// `onInterpolationStart` callback): runs when a position packet starts a new interpolation.
pub(super) fn on_interpolation_start(_e: &mut Entity) {}

/// `setPos(x, y, z)` overrides: true when handled (the generic one moves the entity and its box).
pub(super) fn set_pos(_st: &mut State, _cx: &mut Ctx, _h: H, _p: golem_math::Vec3) -> bool {
    false
}

/// Entity.baseTick() -> checkBelowWorld(): onBelowWorld() discards a non-living entity.
/// Returns true when the entity was removed.
fn below_world(st: &mut State, cx: &mut Ctx, h: H) -> bool {
    if st.store.e(h).position.y < (cx.level.min_y - 64) as f64 {
        st.remove_entity(cx, h);
        return true;
    }
    false
}

/// `EyeOfEnder.tick()` on the client.
fn eye_of_ender(st: &mut State, cx: &mut Ctx, h: H) {
    if below_world(st, cx, h) {
        return;
    }
    st.remote_tick(cx, h, RemoteTraits::EYE_OF_ENDER, |b, w, _| {
        b.eye_of_ender_tick(w);
        true
    });
}

/// `FireworkRocketEntity.tick()` for a rocket that is not attached. Returns false for an attached
/// rocket, which the generic path (`tick.rs` `firework_tick`) ticks.
fn firework_rocket(st: &mut State, cx: &mut Ctx, h: H) -> bool {
    let e = st.store.e(h);
    // isAttachedToEntity(): DATA_ATTACHED_TO_TARGET is present
    if let Some(acc) = e.info.acc("FireworkRocketEntity", "DATA_ATTACHED_TO_TARGET") {
        if matches!(e.data(acc), Some(EntityData::OptionalUnsignedInt(Some(_)))) {
            return false;
        }
    }
    let shot_at_angle = e.info.acc("FireworkRocketEntity", "DATA_SHOT_AT_ANGLE").is_some_and(|a| e.data_bool(a));
    if below_world(st, cx, h) {
        return true;
    }
    // Projectile.tick(): checkLeftOwner, then the hit test of the move
    update_left_owner(st, cx, h);
    let candidates = sweep_candidates(st, cx, h, false);
    let margin = margin_of(st.store.e(h));
    let level = cx.level;
    let table = Table::get(cx.v);
    let clip = move |from: Vec3, to: Vec3| block_clip(level, table, from, to);
    st.remote_tick(cx, h, RemoteTraits::FIREWORK_ROCKET, |b, w, _| {
        b.firework_rocket_tick(w, shot_at_angle, Sweep { candidates: &candidates, margin, clip });
        true
    });
    true
}

/// `FishingHook.tick()` on the client.
fn fishing_hook(st: &mut State, cx: &mut Ctx, h: H) {
    // the first line of the tick: syncronizedRandom.setSeed(uuid.leastSignificantBits ^ gameTime)
    let seed = (st.store.e(h).uuid as u64 as i64) ^ st.game_time;
    st.store.e_mut(h).class_state.misc.sync_random.set_seed(seed);
    // interpolation.interpolate() (26.3 runs it in commonTick, which the generic path does)
    st.interpolate_in_tick(cx, h);
    // super.tick(): Projectile.tick()'s checkLeftOwner, then baseTick's checkBelowWorld
    update_left_owner(st, cx, h);
    if below_world(st, cx, h) {
        return;
    }
    // getPlayerOwner() == null: discard
    if !owner_ent(st, cx, h).is_some_and(|o| is_player(st, o)) {
        st.remove_entity(cx, h);
        return;
    }
    if !st.store.e(h).class_state.misc.bob_seeded {
        let seed = st.store.e(h).uuid as u64 as i64;
        let m = &mut st.store.e_mut(h).class_state.misc;
        m.bob_random = LegacyRandom::new(seed);
        m.bob_seeded = true;
    }
    let hooked = st.store.e(h).class_state.misc.hooked.map(|u| hook_target(st, cx, u));
    let biting = st.store.e(h).info.acc("FishingHook", "DATA_BITING").is_some_and(|a| st.store.e(h).data_bool(a));
    let candidates = sweep_candidates(st, cx, h, true);
    let margin = margin_of(st.store.e(h));
    let level = cx.level;
    let table = Table::get(cx.v);
    let clip = move |from: Vec3, to: Vec3| block_clip(level, table, from, to);
    let env = HookEnv { biting, hooked };
    let misc = st.store.e(h).class_state.misc.clone();
    let (mut phase, mut sync, mut bob) = (misc.hook, misc.sync_random, misc.bob_random);
    let mut outcome = HookOutcome { alive: true, hooked_cleared: false };
    st.remote_tick(cx, h, RemoteTraits::FISHING_HOOK, |b, w, _| {
        outcome = b.fishing_hook_tick(w, &mut phase, &env, Sweep { candidates: &candidates, margin, clip }, &mut sync, &mut bob);
        outcome.alive
    });
    if let Some(e) = st.store.get_mut(h) {
        let m = &mut e.class_state.misc;
        m.hook = phase;
        m.sync_random = sync;
        m.bob_random = bob;
        if outcome.hooked_cleared {
            // setHookedEntity(null): hookedIn and DATA_HOOKED_ENTITY = 0
            m.hooked = None;
            if let Some(acc) = e.info.acc("FishingHook", "DATA_HOOKED_ENTITY") {
                e.set_data(acc, EntityData::Int(0));
            }
        }
    }
}

/// `ExperienceOrb.tick()` on the client.
fn experience_orb(st: &mut State, cx: &mut Ctx, h: H) {
    // interpolation.interpolate() (26.3 runs it in commonTick, which the generic path does)
    st.interpolate_in_tick(cx, h);
    // if (firstTick && isClientSide) firstTick = false; (no other work this tick)
    if st.store.e(h).first_tick {
        st.store.e_mut(h).first_tick = false;
        return;
    }
    // super.tick(): baseTick's checkBelowWorld
    if below_world(st, cx, h) {
        return;
    }
    // age++ runs on every tick but the first, and tickCount counts the first one too
    let expired = st.store.e(h).tick_count - 1 >= 6000;
    let follow = orb_follow(st, cx, h);
    st.remote_tick(cx, h, RemoteTraits::EXPERIENCE_ORB, |b, w, _| b.experience_orb_tick(w, follow, expired));
}

// ---- entities by UUID: the local player or a store entity ----

/// The local player, or a store entity.
#[derive(Clone, Copy)]
enum Ent {
    Local,
    Store(H),
}

fn ent_of(st: &State, h: H) -> Ent {
    if Some(h) == st.player {
        Ent::Local
    } else {
        Ent::Store(h)
    }
}

/// The entity with a UUID (the local player first).
fn find_uuid(st: &State, cx: &Ctx, uuid: u128) -> Option<Ent> {
    if st.player.is_some() && uuid == cx.player_uuid {
        return Some(Ent::Local);
    }
    st.store.all().find(|(_, e)| e.uuid == uuid).map(|(h, _)| ent_of(st, h))
}

/// The store handle of an entity (the local player's).
fn ent_handle(st: &State, ent: Ent) -> H {
    match ent {
        Ent::Local => st.player.expect("the local player is in the store"),
        Ent::Store(h) => h,
    }
}

fn ent_bb(st: &State, cx: &Ctx, ent: Ent) -> AABB {
    match ent {
        Ent::Local => cx.player.get_bounding_box(),
        Ent::Store(h) => st.store.e(h).bb,
    }
}

/// `isAlive()`
fn ent_alive(st: &State, cx: &Ctx, ent: Ent) -> bool {
    match ent {
        Ent::Local => !cx.player.is_dead_or_dying(),
        Ent::Store(h) => st.store.e(h).is_alive(),
    }
}

/// `isPickable()`
fn ent_pickable(st: &State, cx: &Ctx, ent: Ent) -> bool {
    match ent {
        Ent::Local => !cx.player.is_spectator(),
        Ent::Store(h) => st.store.e(h).is_pickable(),
    }
}

/// `getRootVehicle()` as a handle.
fn ent_root(st: &State, ent: Ent) -> H {
    st.root_vehicle(ent_handle(st, ent))
}

/// `instanceof Player`
fn is_player(st: &State, ent: Ent) -> bool {
    match ent {
        Ent::Local => true,
        Ent::Store(h) => st.store.e(h).kind == Kind::RemotePlayer,
    }
}

/// `Projectile.getOwner()`: the owner by UUID.
fn owner_ent(st: &State, cx: &Ctx, h: H) -> Option<Ent> {
    let uuid = st.store.e(h).owner?;
    find_uuid(st, cx, uuid)
}

/// `Projectile.isOutsideOwnerCollisionRange()` for an owner present: none of the owner's root
/// vehicle and its passengers (the pickable ones) intersects `aabb`.
fn outside_owner_box(st: &State, cx: &Ctx, owner: Ent, aabb: &AABB) -> bool {
    let mut stack = vec![ent_root(st, owner)];
    while let Some(m) = stack.pop() {
        let ent = ent_of(st, m);
        if ent_pickable(st, cx, ent) && aabb.intersects(&ent_bb(st, cx, ent)) {
            return false;
        }
        stack.extend(st.store.e(m).passengers.iter().copied());
    }
    true
}

/// `Projectile.checkLeftOwner()`: latched once the projectile is outside its owner's box.
fn update_left_owner(st: &mut State, cx: &Ctx, h: H) {
    if st.store.e(h).class_state.misc.left_owner {
        return;
    }
    let e = st.store.e(h);
    let aabb = e.bb.expand_towards_vec(e.delta_movement).inflate1(1.0);
    let left = match owner_ent(st, cx, h) {
        None => true,
        Some(owner) => outside_owner_box(st, cx, owner, &aabb),
    };
    st.store.e_mut(h).class_state.misc.left_owner = left;
}

/// The bounding boxes of the entities `Projectile.canHitEntity` accepts (and the hook's
/// `ItemEntity` clause), in level order, for a sweep from `h`.
fn sweep_candidates(st: &State, cx: &Ctx, h: H, hook: bool) -> Vec<AABB> {
    let owner = owner_ent(st, cx, h);
    let left = st.store.e(h).class_state.misc.left_owner;
    let owner_root = owner.map(|o| ent_root(st, o));
    let mut out = Vec::new();
    for (ch, e) in st.store.all() {
        if ch == h {
            continue;
        }
        let ent = ent_of(st, ch);
        let alive = ent_alive(st, cx, ent);
        // canBeHitByProjectile() && (owner == null || leftOwner || !owner.isPassengerOfSameVehicle(entity))
        let same_vehicle = owner_root.is_some_and(|r| r == ent_root(st, ent));
        let projectile_ok = alive && ent_pickable(st, cx, ent) && (owner.is_none() || left || !same_vehicle);
        let ok = if hook { projectile_ok || (alive && e.kind == Kind::Item) } else { projectile_ok };
        if ok {
            out.push(ent_bb(st, cx, ent));
        }
    }
    out
}

/// `computeMargin(source)`: `Math.max(0.0F, Math.min(0.3F, (tickCount - 2) / 20.0F))`
fn margin_of(e: &Entity) -> f32 {
    f32::min(0.3, (e.tick_count - 2) as f32 / 20.0).max(0.0)
}

/// `ClipContext.Block.COLLIDER` with no fluids: the block a move hits, and where.
fn block_clip(level: &golem_world::Level, table: &Table, from: Vec3, to: Vec3) -> Option<(BlockPos, Vec3)> {
    match clip_collider(level, table, from, to) {
        Hit::Block { pos, location, .. } => Some((pos, location)),
        _ => None,
    }
}

/// `hookedIn` of the hook as its tick reads it: `setPos` target and interactability.
fn hook_target(st: &State, cx: &Ctx, uuid: u128) -> HookTarget {
    let Some(ent) = find_uuid(st, cx, uuid) else {
        // removed: `hookedIn.isRemoved()`
        return HookTarget { set_pos: Vec3::ZERO, valid: false };
    };
    let (pos, height, alive, spectator) = match ent {
        Ent::Local => (cx.player.position(), cx.player.get_bb_height() as f64, !cx.player.is_dead_or_dying(), cx.player.is_spectator()),
        Ent::Store(h) => {
            let e = st.store.e(h);
            (e.position, e.dimensions.height as f64, e.is_alive(), st.is_spectator(e, None))
        }
    };
    // getY(0.8): y + getBbHeight() * 0.8
    HookTarget { set_pos: Vec3::new(pos.x, pos.y + height * 0.8, pos.z), valid: alive && !spectator }
}

// ---- ExperienceOrb.followNearbyPlayer ----

/// A player in the level: its position, eye height and state.
struct PlayerView {
    uuid: u128,
    pos: Vec3,
    eye: f64,
    spectator: bool,
    dead: bool,
}

fn player_view(st: &State, cx: &Ctx, ent: Ent) -> Option<PlayerView> {
    match ent {
        Ent::Local => Some(PlayerView {
            uuid: cx.player_uuid,
            pos: cx.player.position(),
            eye: cx.player.get_eye_height() as f64,
            spectator: cx.player.is_spectator(),
            dead: cx.player.is_dead_or_dying(),
        }),
        Ent::Store(h) => {
            let e = st.store.e(h);
            if e.kind != Kind::RemotePlayer {
                return None;
            }
            Some(PlayerView { uuid: e.uuid, pos: e.position, eye: e.dimensions.eye_height as f64, spectator: st.is_spectator(e, None), dead: e.health() <= 0.0 })
        }
    }
}

/// `ExperienceOrb.followNearbyPlayer()`'s target, with the orb's `followingPlayer` state:
/// the followed player is kept while it is not a spectator and within 8 blocks (`distanceToSqr <= 64`);
/// otherwise `Level.getNearestPlayer(this, 8.0)` (the first of equal distances, not a spectator), kept
/// only when that player is not dead. Returns the point the orb moves towards.
fn orb_follow(st: &mut State, cx: &Ctx, h: H) -> Option<Vec3> {
    let pos = st.store.e(h).position;
    let cur = st.store.e(h).class_state.misc.following;
    // the followed player as it is now (a player that left the level keeps its last state)
    let resolved = cur.and_then(|f| find_uuid(st, cx, f.uuid).and_then(|ent| player_view(st, cx, ent)));
    let need = match cur {
        None => true,
        Some(f) => {
            let (p, spectator) = match &resolved {
                Some(v) => (v.pos, v.spectator),
                None => (f.pos, false),
            };
            let (dx, dy, dz) = (p.x - pos.x, p.y - pos.y, p.z - pos.z);
            spectator || dx * dx + dy * dy + dz * dz > 64.0
        }
    };
    let mut following = cur;
    if need {
        // getNearestPlayer(this, 8.0): players not spectating, strictly nearer than 8 blocks
        let mut views: Vec<PlayerView> = Vec::new();
        if st.player.is_some() {
            views.extend(player_view(st, cx, Ent::Local));
        }
        for (ch, e) in st.store.all() {
            if e.kind == Kind::RemotePlayer {
                views.extend(player_view(st, cx, Ent::Store(ch)));
            }
        }
        let mut best: Option<(f64, PlayerView)> = None;
        for v in views.into_iter().filter(|v| !v.spectator) {
            let (dx, dy, dz) = (v.pos.x - pos.x, v.pos.y - pos.y, v.pos.z - pos.z);
            let dist = dx * dx + dy * dy + dz * dz;
            if dist < 8.0 * 8.0 && best.as_ref().map_or(true, |(b, _)| dist < *b) {
                best = Some((dist, v));
            }
        }
        following = match best {
            Some((_, v)) if !v.dead => Some(FollowedPlayer { uuid: v.uuid, pos: v.pos, eye: v.eye }),
            _ => None,
        };
    } else if let Some(v) = resolved {
        following = Some(FollowedPlayer { uuid: v.uuid, pos: v.pos, eye: v.eye });
    }
    st.store.e_mut(h).class_state.misc.following = following;
    // player.getY() + player.getEyeHeight() / 2.0
    following.map(|f| Vec3::new(f.pos.x, f.pos.y + f.eye / 2.0, f.pos.z))
}
