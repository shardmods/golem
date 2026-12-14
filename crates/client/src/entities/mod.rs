//! Entities: the client's entity store, as `ClientLevel` and `ClientPacketListener` maintain it
//! (see crates/client/ARCHITECTURE.md for the hook contract).
//!
//! * [`store`]: lookup, entity sections and the tick list, in vanilla's iteration orders.
//! * [`entity`]: one entity (`Entity` / `LivingEntity` state, interpolation, dimensions).
//! * [`kinds`]: per entity type facts derived from the extracted game data.
//! * [`handlers`]: the `ClientPacketListener.handle*` methods about entities.
//! * [`tick`]: `ClientLevel.tickEntities()` and the per-class `tick()` bodies.
//! * [`world`]: the movement simulation's view of other entities (`getEntityCollisions`, ...).
//!
//! The local player is an entity like any other for ordering and for riding relations, but its
//! movement state lives in `golem_sim::LocalPlayer`; the store keeps a mirror slot for it.

mod attached;
pub(crate) mod remote;
pub mod entity;
pub mod equipment;
#[cfg(test)]
mod golden;
mod handlers;
pub mod kinds;
pub mod store;
mod tick;
pub mod tickrate;
mod vehicles;
pub mod world;

use crate::client::Client;
use crate::input::InputEvent;
use entity::{Entity, H};
use golem::version::Version;
use golem_math::{Vec3, AABB};
use golem_proto::cb::CbPlayPacket;
use golem_sim::{LocalPlayer, WorldBorder};
use golem_world::Level;
use kinds::{Kind, Types};
use std::collections::HashMap;
use store::Store;

/// `PlayerInfo` (tab list entry) as far as entities need it.
#[derive(Clone, Debug)]
pub struct PlayerInfo {
    pub name: String,
    /// `GameType` id.
    pub game_mode: i32,
}

/// `PlayerTeam` as far as entities need it.
#[derive(Clone, Debug, Default)]
pub struct Team {
    /// `Team.CollisionRule` ordinal: 0 always, 1 never, 2 push other teams, 3 push own team.
    pub collision_rule: i32,
}

/// This subsystem's state, stored in `Client::entities`. Reset when a new level is joined.
#[derive(Default)]
pub struct State {
    pub store: Store,
    /// The local player's slot.
    pub(crate) player: Option<H>,
    /// `ClientPacketListener.playerInfoMap`
    pub player_infos: HashMap<u128, PlayerInfo>,
    /// Some entry of `player_infos` is in spectator mode (lets `is_spectator` skip the lookup
    /// for every remote player every tick). Kept by `refresh_spectators`.
    any_spectator: bool,
    /// `Scoreboard.teamsByName`
    pub teams: HashMap<String, Team>,
    /// `Scoreboard.teamsByPlayer`: scoreboard name -> team name
    pub team_of: HashMap<String, String>,
    /// `ClientPacketListener.removedPlayerVehicleId`
    pub(crate) removed_player_vehicle_id: Option<i32>,
    /// Entity id of `Minecraft.getCameraEntity()` when it is not the local player.
    pub camera: Option<i32>,
    /// `level.dimension()` (from the login / respawn spawn info).
    pub dimension: Option<String>,
    /// The last `ClientboundRespawnPacket` changed the dimension (the core builds a new level).
    pub(crate) respawn_changed_dimension: bool,
    /// The connection's game version is 26.3 or later (for code without a `Ctx`).
    pub(crate) v_26_3: bool,
    /// The connection's game version is 26.1.x.
    pub(crate) v_26_1: bool,
    /// `ClientLevel.tickRateManager()`
    pub tick_rate: tickrate::TickRate,
    /// `Player.isHolding(CARROT_ON_A_STICK)`, `isHolding(WARPED_FUNGUS_ON_A_STICK)` for the
    /// local player, as of the start of the tick.
    pub(crate) holding_sticks: [bool; 2],
    /// `ClientLevel.getGameTime()` (`set_time`, then +1 per `ClientLevel.tick` while the tick
    /// rate manager runs normally)
    pub game_time: i64,
}

/// One candidate of the ray-pick (`ProjectileUtil.getEntityHitResult`).
#[derive(Clone, Copy, Debug)]
pub struct PickCandidate {
    pub id: i32,
    /// `getBoundingBox()`
    pub bb: AABB,
    /// `getPickRadius()`
    pub pick_radius: f32,
    /// `canBePickedFromInside()`
    pub can_be_picked_from_inside: bool,
    /// `entity.getRootVehicle() == player.getRootVehicle()`
    pub same_root_vehicle: bool,
}

/// What entity code needs from the rest of the client while it runs.
pub struct Ctx<'a> {
    pub v: Version,
    pub level: &'a Level,
    pub border: &'a WorldBorder,
    /// Block-entity collision shapes (shulker lids) for collision queries (`SimWorld::block_shapes`).
    pub block_shapes: &'a crate::simworld::LevelShapes,
    pub player: &'a mut LocalPlayer,
    /// The local player's entity id, UUID and profile name.
    pub player_id: i32,
    pub player_uuid: u128,
    pub player_name: &'a str,
    /// The connection's tags (entity type tags such as `can_turn_in_boats`).
    pub tags: &'a crate::registry::Tags,
    /// The registries' element lists the server sent (`painting_variant` ids).
    pub registries: &'a crate::registry::Registries,
}

impl Ctx<'_> {
    /// Whether the fluid at `pos` is lava (`None`: chunk not loaded).
    pub(crate) fn level_fluid_is_lava(&self, pos: golem_math::BlockPos) -> Option<bool> {
        use golem_sim::World;
        let w = crate::simworld::SimWorld { level: self.level, table: crate::simworld::StateTable::get(self.v), border: self.border, block_shapes: Some(self.block_shapes) };
        Some(w.fluid_state(pos).kind == golem_sim::FluidKind::Lava)
    }
}

impl State {
    fn types(v: Version) -> &'static Types {
        Types::get(v)
    }

    /// `ClientLevel.getEntity(id)`.
    pub fn entity(&self, id: i32) -> Option<&Entity> {
        self.store.by_id(id).and_then(|h| self.store.get(h))
    }

    /// `ClientLevel.entitiesForRendering()`: all entities in lookup order. The local player's
    /// entry mirrors the simulation's position and bounding box as of the last sync point
    /// (packet handling and every entity tick).
    pub fn entities(&self) -> impl Iterator<Item = &Entity> + '_ {
        self.store.all().map(|(_, e)| e)
    }

    /// `entity.getBoundingBox()` by id.
    pub fn bounding_box(&self, id: i32) -> Option<AABB> {
        self.entity(id).map(|e| e.bb)
    }

    /// `Level.getEntities(except, bb)` in vanilla's order: ids of the entities whose bounding
    /// box intersects `bb` (`except`: an entity id to leave out, usually the local player).
    pub fn entities_intersecting(&self, except: Option<i32>, bb: &AABB) -> Vec<i32> {
        let mut out = Vec::new();
        self.store.for_each_in(bb, |_, e| e.bb, |_, e| {
            if Some(e.id) != except {
                out.push(e.id);
            }
            true
        });
        out
    }

    /// `Level.getEntities(player, area, EntitySelector.CAN_BE_PICKED)` in vanilla's order: the
    /// entities a ray-pick considers (not spectators, `isPickable()`), the local player excluded.
    pub fn pickable_entities(&self, area: &AABB) -> Vec<PickCandidate> {
        let mut out = Vec::new();
        let player_root = self.player.map(|p| self.root_vehicle(p));
        self.store.for_each_in(area, |_, e| e.bb, |h, e| {
            if Some(h) != self.player && !self.is_spectator(e, None) && e.is_pickable() {
                out.push(PickCandidate {
                    id: e.id,
                    bb: e.bb,
                    pick_radius: e.info.pick_radius,
                    can_be_picked_from_inside: true,
                    same_root_vehicle: player_root == Some(self.root_vehicle(h)),
                });
            }
            true
        });
        out
    }

    /// The local player's vehicle (`player.getVehicle()`), by entity id.
    pub fn player_vehicle(&self) -> Option<i32> {
        let p = self.store.get(self.player?)?;
        self.store.get(p.vehicle?).map(|v| v.id)
    }

    /// `Player.isSpectator()` for any entity (`Entity.isSpectator()` is false for non-players).
    pub(crate) fn is_spectator(&self, e: &Entity, local: Option<&LocalPlayer>) -> bool {
        match e.kind {
            Kind::RemotePlayer => {
                debug_assert_eq!(self.any_spectator, self.player_infos.values().any(|i| i.game_mode == 3), "player_infos changed without refresh_spectators");
                self.any_spectator && self.player_infos.get(&e.uuid).map(|i| i.game_mode == 3).unwrap_or(false)
            }
            Kind::LocalPlayer => local.map(|p| p.is_spectator()).unwrap_or(e.no_physics),
            _ => false,
        }
    }

    /// Call after changing `player_infos`.
    pub(crate) fn refresh_spectators(&mut self) {
        self.any_spectator = self.player_infos.values().any(|i| i.game_mode == 3);
    }

    /// `Team.CollisionRule` of `entity.getTeam()` (`ALWAYS` without a team) and the team name.
    fn team_rule(&self, scoreboard_name: &str) -> (i32, Option<&str>) {
        match self.team_of.get(scoreboard_name) {
            Some(t) => (self.teams.get(t).map(|t| t.collision_rule).unwrap_or(0), Some(t.as_str())),
            None => (0, None),
        }
    }

    /// The team half of `EntitySelector.pushableBy(pusher).test(local player)`.
    pub(crate) fn team_allows_push(&self, pusher_name: &str, pushed_name: &str) -> bool {
        const NEVER: i32 = 1;
        const PUSH_OTHER_TEAMS: i32 = 2;
        const PUSH_OWN_TEAM: i32 = 3;
        let (own_rule, own_team) = self.team_rule(pusher_name);
        if own_rule == NEVER {
            return false;
        }
        let (their_rule, their_team) = self.team_rule(pushed_name);
        if their_rule == NEVER {
            return false;
        }
        // ownTeam != null && ownTeam.isAlliedTo(theirTeam)
        let same_team = own_team.is_some() && own_team == their_team;
        if (own_rule == PUSH_OWN_TEAM || their_rule == PUSH_OWN_TEAM) && same_team {
            false
        } else {
            own_rule != PUSH_OTHER_TEAMS && their_rule != PUSH_OTHER_TEAMS || same_team
        }
    }

    /// Start over with an empty level (`new ClientLevel`).
    pub(crate) fn reset_level(&mut self) {
        // a new ClientLevel has a new TickRateManager
        self.tick_rate = Default::default();
        self.store.clear();
        self.player = None;
        self.removed_player_vehicle_id = None;
        self.camera = None;
    }

    /// The local player's slot, creating it the way `handleLogin` / `handleRespawn` add the
    /// player to the level (`level.addEntity(player)`).
    pub(crate) fn ensure_player(&mut self, cx: &mut Ctx) -> H {
        if let Some(h) = self.player {
            return h;
        }
        let types = Self::types(cx.v);
        let type_id = types.player as i32;
        let info = types.info(type_id).expect("player entity type");
        let mut e = Entity::new(cx.player_id, cx.player_uuid, type_id, info);
        e.kind = Kind::LocalPlayer;
        e.scoreboard_name = cx.player_name.to_owned();
        mirror_player(&mut e, cx.player);
        // ClientLevel.addEntity: removeEntity(id, DISCARDED) first
        if let Some(old) = self.store.by_id(cx.player_id) {
            self.remove_entity(cx, old);
        }
        let h = self.store.add(e, true);
        self.player = Some(h);
        h
    }

    /// Copy the simulated player's position, rotation and bounding box into its store slot.
    pub(crate) fn sync_player(&mut self, cx: &mut Ctx) {
        if cx.player.is_removed() {
            // LocalPlayer.tickDeath at deathTime 20: remove(KILLED) -> setRemoved: stopRiding,
            // ClientLevel drops it from the lookup and the tick list (tickEntities never ticks it
            // again); a respawn adds the new player.
            if let Some(h) = self.player {
                self.remove_entity(cx, h);
                cx.player.set_vehicle(None);
            }
            return;
        }
        let h = self.ensure_player(cx);
        let p = cx.player.position();
        self.store.set_pos_raw(h, p.x, p.y, p.z, true);
        mirror_player(self.store.e_mut(h), cx.player);
        self.refresh_vehicle_state(cx);
    }
}

fn mirror_player(e: &mut Entity, p: &LocalPlayer) {
    e.position = p.position();
    e.block_position = p.block_position();
    e.bb = p.get_bounding_box();
    e.y_rot = p.get_y_rot();
    e.x_rot = p.get_x_rot();
    e.delta_movement = p.get_delta_movement();
    e.on_ground = p.on_ground();
    e.no_physics = p.no_physics;
}

/// Build the per-call context from the client. `None` before the level exists.
macro_rules! ctx {
    ($c:expr) => {{
        match &mut $c.play {
            Some(pl) => Some(Ctx {
                v: $c.v,
                level: &pl.level,
                border: &pl.border,
                block_shapes: &$c.interact.block_entities.shapes,
                player: &mut pl.player,
                player_id: pl.player_id,
                player_uuid: $c.cfg.uuid,
                player_name: &$c.cfg.name,
                tags: &$c.tags,
                registries: &$c.registries,
            }),
            None => None,
        }
    }};
}
pub(crate) use ctx;

/// Called for every play-phase clientbound packet, before the core handler.
pub(crate) fn on_packet(c: &mut Client, p: &CbPlayPacket) {
    c.entities.v_26_3 = c.v >= Version::V26_3;
    c.entities.v_26_1 = c.v == Version::V26_1;
    match p {
        // handleLogin builds a new level; the core creates `Play` right after this hook.
        CbPlayPacket::Login(p) => {
            c.entities.reset_level();
            c.entities.dimension = Some(p.spawn_info.dimension.clone());
            c.entities.player_infos.clear();
            c.entities.refresh_spectators();
            c.entities.teams.clear();
            c.entities.team_of.clear();
            return;
        }
        CbPlayPacket::StartConfiguration(_) => {
            c.entities.reset_level();
            return;
        }
        _ => {}
    }
    // Packets that do not need a level.
    if handlers::handle_global(&mut c.entities, p) {
        return;
    }
    let Some(mut cx) = ctx!(c) else { return };
    handlers::handle(&mut c.entities, &mut cx, p);
    c.flush_player_out();
    sync_hands_busy(c);
    // handleAnimate (<= 26.2): actions 0 / 3 swing the entity's main / off hand; for the local
    // player LocalPlayer.swing(hand) also sends ServerboundSwingPacket. (26.3 dropped them.)
    if let CbPlayPacket::Animate(a) = p {
        let is_local = c.play.as_ref().is_some_and(|pl| pl.player_id == a.id);
        // WAKE_UP (action 2; 26.3 renumbered it to 0): ((Player)entity).stopSleepInBed(false, false)
        let wake = if c.v >= Version::V26_3 { 0 } else { 2 };
        if is_local && a.action == wake {
            let bed = match c.play.as_mut() {
                Some(pl) => {
                    let w = crate::simworld::SimWorld { level: &pl.level, table: c.tags.state_table(c.v), border: &pl.border, block_shapes: None };
                    pl.player.stop_sleeping(&w)
                }
                None => None,
            };
            // state.getBlock() instanceof BedBlock (26.3: AbstractBedBlock):
            // level.setBlockAndUpdate(bedPos, state.setValue(OCCUPIED, false)); onStopSleeping is server-side
            if let Some(bed) = bed {
                let t = crate::interact::world::Table::get(c.v);
                let state = c.play.as_ref().map(|pl| pl.level.get(bed.x, bed.y, bed.z)).unwrap_or(0);
                if t.instance_of(state, if c.v >= Version::V26_3 { "AbstractBedBlock" } else { "BedBlock" }) {
                    crate::interact::level::set_block(c, bed, t.with_bool(state, "occupied", false), 3);
                }
            }
        }
        if is_local && c.v < Version::V26_3 && (a.action == 0 || a.action == 3) {
            use golem_proto::sb::{self, SbPlayPacket as SP};
            use golem_proto::Serverbound;
            let hand = if a.action == 0 { golem_proto::types::Hand::MainHand } else { golem_proto::types::Hand::OffHand };
            c.send(Serverbound::Play(SP::Swing(sb::Swing { hand })));
        }
    }
}

/// `LocalPlayer.handsBusy` (set by `rideTick` while rowing a boat, cleared by `removeVehicle`)
/// lives in the movement simulation; the interact module reads its copy.
pub(crate) fn sync_hands_busy(c: &mut Client) {
    if let Some(pl) = &c.play {
        c.interact.hands_busy = pl.player.hands_busy;
    }
}

/// Called for every input event. Return true if this subsystem consumed it.
pub(crate) fn on_input(c: &mut Client, ev: &InputEvent) -> bool {
    // a rendered frame: EntityRenderer.shouldRender resolves delayed leash holders
    if matches!(ev, InputEvent::Frame) {
        c.entities.resolve_leashes();
    }
    false
}

/// `entity.discard()` on the client (`ClientLevel.removeEntity(id, DISCARDED)`).
pub(crate) fn discard(c: &mut Client, id: i32) {
    let Some(mut cx) = ctx!(c) else { return };
    if let Some(h) = c.entities.store.by_id(id) {
        c.entities.remove_entity(&mut cx, h);
    }
}

/// `level.tickRateManager().tick()` at the start of `Minecraft.tick()` (with a level, not paused).
pub(crate) fn tick_rate_tick(c: &mut Client) {
    if c.play.is_some() {
        c.entities.tick_rate.tick();
    }
}

/// `ClientLevel.tickEntities()`: ticks every entity in vanilla's order. The local player is one
/// of them; `Client::tick_player` runs at its position in that order.
pub(crate) fn tick_entities(c: &mut Client) {
    tick::tick_entities(c);
}

/// `ClientLevel.onChunkLoaded` / `ClientLevel.unload`: entity sections of a chunk start or stop
/// ticking with the chunk. Called by the hooks below from the chunk packets.
pub(crate) fn chunk_ticking(st: &mut State, cx: i32, cz: i32, loaded: bool) {
    let always = |e: &Entity| matches!(e.kind, Kind::LocalPlayer | Kind::RemotePlayer);
    if loaded {
        st.store.start_ticking(cx, cz, always);
    } else {
        st.store.stop_ticking(cx, cz, always);
    }
}

/// Offsets used by siblings for ray-picking: `entity.getBoundingBox().inflate(entity.getPickRadius())`
/// candidates are produced from [`State::entities`]; this is the `isPickable()` test.
pub fn is_pickable(e: &Entity) -> bool {
    e.is_pickable()
}

#[allow(dead_code)]
pub(crate) fn vec3(v: &golem_proto::types::Vec3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}
