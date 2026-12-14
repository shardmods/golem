//! Read-only views of a bot for callers: player state, blocks, ray casts.

use crate::bot::BotCore;
use golem_math::{BlockPos, Vec3, AABB};

/// A snapshot of the bot's own player.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerState {
    pub name: String,
    pub phase: &'static str,
    /// `player_loaded` sent.
    pub spawned: bool,
    /// Ticks run in a world since connecting.
    pub tick: u64,
    pub in_world: bool,
    pub pos: [f64; 3],
    pub vel: [f64; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub on_ground: bool,
    pub horizontal_collision: bool,
    pub in_water: bool,
    pub sneaking: bool,
    pub sprinting: bool,
    pub flying: bool,
    pub health: f32,
    pub food: i32,
    pub saturation: f32,
    pub xp_level: i32,
    /// 0 survival, 1 creative, 2 adventure, 3 spectator.
    pub game_mode: u8,
    pub dimension: String,
    pub held_slot: i32,
    pub chunks: usize,
    pub entities: usize,
    pub chat_seq: u64,
    pub teleports: u32,
    pub pending_actions: usize,
    pub disconnect_reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BlockInfo {
    pub state: u32,
    pub name: &'static str,
    pub props: Vec<(&'static str, &'static str)>,
    /// False when the chunk is not loaded (the state is then void air).
    pub loaded: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RayHit {
    pub pos: [i32; 3],
    pub point: [f64; 3],
    /// down, up, north, south, west, east
    pub face: &'static str,
    pub distance: f64,
    pub block: BlockInfo,
}

impl BotCore {
    pub fn player_state(&self) -> PlayerState {
        let mut s = PlayerState {
            name: self.cfg.name.clone(),
            phase: self.phase.name(),
            spawned: self.spawned(),
            tick: self.ticks,
            in_world: false,
            pos: [0.0; 3],
            vel: [0.0; 3],
            yaw: 0.0,
            pitch: 0.0,
            on_ground: false,
            horizontal_collision: false,
            in_water: false,
            sneaking: false,
            sprinting: false,
            flying: false,
            health: self.obs.health,
            food: self.obs.food,
            saturation: self.obs.saturation,
            xp_level: self.obs.xp_level,
            game_mode: self.obs.game_mode,
            dimension: self.obs.dimension.clone(),
            held_slot: self.obs.held_slot,
            chunks: 0,
            entities: self.obs.entities.len(),
            chat_seq: self.obs.chat_seq,
            teleports: self.obs.teleports,
            pending_actions: self.actions.pending(),
            disconnect_reason: self.disconnect_reason.clone(),
        };
        if let Some(pl) = &self.client.play {
            let p = &pl.player;
            let snap = p.snapshot();
            s.in_world = true;
            s.pos = [snap.x, snap.y, snap.z];
            s.vel = [snap.dx, snap.dy, snap.dz];
            s.yaw = snap.y_rot;
            s.pitch = snap.x_rot;
            s.on_ground = snap.on_ground;
            s.horizontal_collision = snap.horizontal_collision;
            s.in_water = snap.in_water;
            s.sneaking = snap.crouching;
            s.sprinting = p.is_sprinting();
            s.flying = snap.flying;
            s.chunks = pl.level.chunk_count();
        }
        s
    }

    pub fn block_at(&self, x: i32, y: i32, z: i32) -> Option<BlockInfo> {
        let pl = self.client.play.as_ref()?;
        let state = pl.level.get(x, y, z) as u32;
        Some(self.block_info(state, pl.level.has_chunk(x >> 4, z >> 4)))
    }

    fn block_info(&self, state: u32, loaded: bool) -> BlockInfo {
        let data = golem::data::get(self.cfg.version);
        match data.get_state(state) {
            Some(_) => BlockInfo { state, name: data.state_block(state).name, props: data.state_props(state).collect(), loaded },
            None => BlockInfo { state, name: "?", props: Vec::new(), loaded },
        }
    }

    /// First block whose outline the line of sight hits within `max_distance` blocks of the
    /// eye (what the crosshair is on, ignoring entities and fluids).
    pub fn raycast(&self, max_distance: f64) -> Option<RayHit> {
        let pl = self.client.play.as_ref()?;
        let from = pl.player.get_eye_position();
        let look = pl.player.get_look_angle();
        self.raycast_from(from, look, max_distance)
    }

    pub fn raycast_from(&self, from: Vec3, dir: Vec3, max_distance: f64) -> Option<RayHit> {
        let pl = self.client.play.as_ref()?;
        let data = golem::data::get(self.cfg.version);
        let to = from.add(dir.x * max_distance, dir.y * max_distance, dir.z * max_distance);
        let level = &pl.level;
        golem_sim::clip::traverse_blocks(from, to, |pos: BlockPos| {
            let state = level.get(pos.x, pos.y, pos.z) as u32;
            let boxes = data.outline_boxes(state);
            if boxes.is_empty() {
                return None;
            }
            let aabbs: Vec<AABB> = boxes.iter().map(|a| AABB::new(a.min[0], a.min[1], a.min[2], a.max[0], a.max[1], a.max[2])).collect();
            let (point, face) = AABB::clip_boxes(aabbs.iter(), from, to, pos)?;
            let d = ((point.x - from.x).powi(2) + (point.y - from.y).powi(2) + (point.z - from.z).powi(2)).sqrt();
            Some(RayHit {
                pos: [pos.x, pos.y, pos.z],
                point: [point.x, point.y, point.z],
                face: ["down", "up", "north", "south", "west", "east"][face as usize],
                distance: d,
                block: self.block_info(state, true),
            })
        })
    }
}
