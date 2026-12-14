//! What a controller wants to know that the movement simulation does not need: chat, other
//! entities, health, the open screen, the inventory. Read off the clientbound stream as it
//! arrives. This is a view for callers, not client behaviour: nothing here influences what the
//! bot sends. As the client crate's own subsystems (entities, inventory, chat) grow, queries
//! should move to them; the shapes returned to callers can stay.

use golem::version::CbPlay;
use golem::wire::Rd;
use golem_item::text::Text;
use golem_proto::cb::{CbPlayPacket as CP, VecDelta};
use golem_proto::Version;
use std::collections::{HashMap, VecDeque};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatKind {
    System,
    ActionBar,
    Player,
    Disguised,
}

impl ChatKind {
    pub fn name(self) -> &'static str {
        match self {
            ChatKind::System => "system",
            ChatKind::ActionBar => "action_bar",
            ChatKind::Player => "player",
            ChatKind::Disguised => "disguised",
        }
    }
}

#[derive(Clone, Debug)]
pub struct ChatLine {
    /// Counts lines since the bot connected; use it to poll "everything after N".
    pub seq: u64,
    pub kind: ChatKind,
    /// Sender's display name for player and disguised chat.
    pub sender: Option<String>,
    pub text: String,
}

#[derive(Clone, Debug)]
pub struct EntityInfo {
    pub id: i32,
    pub uuid: u128,
    /// Id into `minecraft:entity_type`.
    pub kind: i32,
    pub pos: [f64; 3],
    pub y_rot: f32,
    pub x_rot: f32,
    pub on_ground: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    pub container_id: i32,
    /// Id into `minecraft:menu`.
    pub kind: i32,
    pub title: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Slot {
    pub item: i32,
    pub count: i32,
}

/// Things the driver itself needs from a frame it has just looked at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Peek {
    None,
    ChunkBatchStart,
    Chunk { bytes: usize },
    ChunkBatchFinished,
    /// Handled on the main thread; applies when the frame that handles it has run.
    TickingState { tick_rate: f32, frozen: bool },
    TickingStep { steps: i32 },
    /// A new `ClientLevel` (login or respawn): its `TickRateManager` starts from defaults.
    NewLevel,
}

/// What changed, for subscribers.
#[derive(Clone, Debug)]
pub enum Seen {
    Chat(ChatLine),
    Health { health: f32, food: i32 },
    Death { message: String },
    EntityAdded(i32),
    EntityRemoved(i32),
    Screen(Option<Screen>),
}

pub struct Observer {
    pub track_entities: bool,
    pub chat: VecDeque<ChatLine>,
    pub chat_seq: u64,
    pub entities: HashMap<i32, EntityInfo>,
    pub health: f32,
    pub food: i32,
    pub saturation: f32,
    pub xp_level: i32,
    pub game_mode: u8,
    pub dimension: String,
    pub screen: Option<Screen>,
    /// The player's inventory menu (container 0): 46 slots in menu order once the server sent it.
    pub inventory: Vec<Slot>,
    pub held_slot: i32,
    pub player_id: i32,
    pub deaths: u32,
    /// `player_position` packets: server teleports of the player (the join's, commands', and an
    /// anticheat's setbacks).
    pub teleports: u32,
    /// `interesting[id]`: frames with other ids are skipped after one table lookup.
    interesting: [bool; 256],
}

const CHAT_KEPT: usize = 512;

fn interesting_table(v: Version) -> [bool; 256] {
    use CbPlay::*;
    let mut t = [false; 256];
    for k in [
        ChunkBatchStart, ChunkBatchFinished, LevelChunkWithLight, TickingState, TickingStep, Login, Respawn, SystemChat, PlayerChat, DisguisedChat, SetActionBarText,
        SetHealth, SetExperience, GameEvent, AddEntity, RemoveEntities, MoveEntityPos, MoveEntityPosRot, MoveEntityRot, TeleportEntity, EntityPositionSync, OpenScreen,
        ContainerClose, ContainerSetContent, ContainerSetSlot, SetPlayerInventory, SetHeldSlot, PlayerCombatKill, PlayerPosition,
    ] {
        if let Some(id) = k.id(v.idx()) {
            if (0..256).contains(&id) {
                t[id as usize] = true;
            }
        }
    }
    t
}

impl Observer {
    pub fn new(v: Version, track_entities: bool) -> Observer {
        Observer {
            track_entities,
            chat: VecDeque::new(),
            chat_seq: 0,
            entities: HashMap::new(),
            health: 20.0,
            food: 20,
            saturation: 5.0,
            xp_level: 0,
            game_mode: 0,
            dimension: String::new(),
            screen: None,
            inventory: Vec::new(),
            held_slot: 0,
            player_id: -1,
            deaths: 0,
            teleports: 0,
            interesting: interesting_table(v),
        }
    }

    fn push_chat(&mut self, kind: ChatKind, sender: Option<String>, text: String, seen: &mut Vec<Seen>) {
        let line = ChatLine { seq: self.chat_seq, kind, sender, text };
        self.chat_seq += 1;
        if self.chat.len() == CHAT_KEPT {
            self.chat.pop_front();
        }
        self.chat.push_back(line.clone());
        seen.push(Seen::Chat(line));
    }

    /// Look at one play-state frame (varint id + body).
    pub fn on_play_frame(&mut self, v: Version, frame: &[u8], seen: &mut Vec<Seen>) -> Peek {
        let Some(&first) = frame.first() else { return Peek::None };
        // Play ids are below 0x80 in every supported version, so the id is one byte.
        if first & 0x80 != 0 || !self.interesting[first as usize] {
            return Peek::None;
        }
        let Some(kind) = CbPlay::from_id(v.idx(), first as i32) else { return Peek::None };
        match kind {
            CbPlay::ChunkBatchStart => return Peek::ChunkBatchStart,
            CbPlay::ChunkBatchFinished => return Peek::ChunkBatchFinished,
            CbPlay::LevelChunkWithLight => return Peek::Chunk { bytes: frame.len() },
            CbPlay::MoveEntityRot => return Peek::None,
            CbPlay::AddEntity | CbPlay::RemoveEntities | CbPlay::MoveEntityPos | CbPlay::MoveEntityPosRot | CbPlay::TeleportEntity | CbPlay::EntityPositionSync if !self.track_entities => {
                return Peek::None
            }
            _ => {}
        }
        let mut r = Rd::new(&frame[1..]);
        let Ok(p) = CP::decode_body(kind, v, &mut r) else { return Peek::None };
        match p {
            CP::TickingState(p) => return Peek::TickingState { tick_rate: p.tick_rate, frozen: p.is_frozen },
            CP::TickingStep(p) => return Peek::TickingStep { steps: p.tick_steps },
            CP::Login(p) => {
                self.player_id = p.player_id;
                self.game_mode = p.spawn_info.game_type as u8;
                self.dimension = p.spawn_info.dimension.to_string();
                self.entities.clear();
                self.screen = None;
                return Peek::NewLevel;
            }
            CP::Respawn(p) => {
                self.game_mode = p.spawn_info.game_type as u8;
                self.dimension = p.spawn_info.dimension.to_string();
                self.entities.clear();
                self.screen = None;
                return Peek::NewLevel;
            }
            CP::SystemChat(p) => {
                let kind = if p.overlay { ChatKind::ActionBar } else { ChatKind::System };
                self.push_chat(kind, None, Text(p.content).plain(), seen);
            }
            CP::SetActionBarText(_) => {}
            CP::PlayerChat(p) => {
                let text = match p.unsigned_content {
                    Some(t) => Text(t).plain(),
                    None => p.body.content.clone(),
                };
                self.push_chat(ChatKind::Player, Some(Text(p.chat_type.name).plain()), text, seen);
            }
            CP::DisguisedChat(p) => self.push_chat(ChatKind::Disguised, Some(Text(p.chat_type.name).plain()), Text(p.message).plain(), seen),
            CP::SetHealth(p) => {
                self.health = p.health;
                self.food = p.food;
                self.saturation = p.saturation;
                seen.push(Seen::Health { health: p.health, food: p.food });
            }
            CP::SetExperience(p) => self.xp_level = p.experience_level,
            CP::GameEvent(p) => {
                if p.event == 3 {
                    self.game_mode = p.param as u8;
                }
            }
            CP::PlayerPosition(_) => self.teleports += 1,
            CP::PlayerCombatKill(p) => {
                if p.player_id == self.player_id {
                    self.deaths += 1;
                    seen.push(Seen::Death { message: Text(p.message).plain() });
                }
            }
            CP::AddEntity(p) => {
                let e = EntityInfo {
                    id: p.id,
                    uuid: p.uuid,
                    kind: p.kind,
                    pos: [p.x, p.y, p.z],
                    y_rot: p.y_rot as f32 * 360.0 / 256.0,
                    x_rot: p.x_rot as f32 * 360.0 / 256.0,
                    on_ground: false,
                };
                self.entities.insert(p.id, e);
                seen.push(Seen::EntityAdded(p.id));
            }
            CP::RemoveEntities(p) => {
                for id in p.entity_ids {
                    if self.entities.remove(&id).is_some() {
                        seen.push(Seen::EntityRemoved(id));
                    }
                }
                if self.entities.capacity() >= 64 && self.entities.len() * 4 < self.entities.capacity() {
                    self.entities.shrink_to((self.entities.len() * 2).max(16));
                }
            }
            CP::MoveEntityPos(p) => self.move_entity(p.entity_id, &p.delta, None, p.on_ground),
            CP::MoveEntityPosRot(p) => self.move_entity(p.entity_id, &p.delta, Some((p.y_rot, p.x_rot)), p.on_ground),
            CP::EntityPositionSync(p) => {
                if let Some(e) = self.entities.get_mut(&p.id) {
                    e.pos = [p.position.x, p.position.y, p.position.z];
                    e.y_rot = p.y_rot;
                    e.x_rot = p.x_rot;
                    e.on_ground = p.on_ground;
                }
            }
            CP::TeleportEntity(p) => {
                // Relative flags: bit 0 x, 1 y, 2 z, 3 y_rot, 4 x_rot.
                if let Some(e) = self.entities.get_mut(&p.id) {
                    let c = &p.change;
                    let rel = p.relatives as u32;
                    let np = [c.position.x, c.position.y, c.position.z];
                    for i in 0..3 {
                        e.pos[i] = if rel & (1 << i) != 0 { e.pos[i] + np[i] } else { np[i] };
                    }
                    e.y_rot = if rel & 8 != 0 { e.y_rot + c.y_rot } else { c.y_rot };
                    e.x_rot = if rel & 16 != 0 { e.x_rot + c.x_rot } else { c.x_rot };
                    e.on_ground = p.on_ground;
                }
            }
            CP::OpenScreen(p) => {
                let s = Screen { container_id: p.container_id, kind: p.kind, title: Text(p.title).plain() };
                self.screen = Some(s.clone());
                seen.push(Seen::Screen(Some(s)));
            }
            CP::ContainerClose(_) => {
                if self.screen.take().is_some() {
                    seen.push(Seen::Screen(None));
                }
            }
            CP::ContainerSetContent(p) => {
                if p.container_id == 0 {
                    self.inventory.clear();
                    self.inventory.extend(p.items.iter().map(|s| Slot { item: s.item, count: s.count }));
                }
            }
            CP::ContainerSetSlot(p) => {
                if p.container_id == 0 {
                    let i = p.slot as usize;
                    if p.slot >= 0 && i < 128 {
                        if self.inventory.len() <= i {
                            self.inventory.resize(i + 1, Slot::default());
                        }
                        self.inventory[i] = Slot { item: p.item_stack.item, count: p.item_stack.count };
                    }
                }
            }
            CP::SetPlayerInventory(p) => {
                // `Inventory` slot numbering (0..8 hotbar, 9..35 main) to inventory-menu slots.
                let menu = match p.slot {
                    0..=8 => Some(36 + p.slot),
                    9..=35 => Some(p.slot),
                    36..=39 => Some(8 - (p.slot - 36)),
                    40 => Some(45),
                    _ => None,
                };
                if let Some(i) = menu {
                    let i = i as usize;
                    if self.inventory.len() <= i {
                        self.inventory.resize(i + 1, Slot::default());
                    }
                    self.inventory[i] = Slot { item: p.contents.item, count: p.contents.count };
                }
            }
            CP::SetHeldSlot(p) => self.held_slot = p.slot,
            _ => {}
        }
        Peek::None
    }

    fn move_entity(&mut self, id: i32, d: &VecDelta, rot: Option<(i8, i8)>, on_ground: bool) {
        let Some(e) = self.entities.get_mut(&id) else { return };
        let mut add = |xa: i16, ya: i16, za: i16| {
            e.pos[0] += xa as f64 / 4096.0;
            e.pos[1] += ya as f64 / 4096.0;
            e.pos[2] += za as f64 / 4096.0;
        };
        match d {
            VecDelta::Linear { xa, ya, za } => add(*xa, *ya, *za),
            VecDelta::Stepped(steps) => {
                for s in steps {
                    add(s.xa, s.ya, s.za);
                }
            }
        }
        if let Some((y, x)) = rot {
            e.y_rot = y as f32 * 360.0 / 256.0;
            e.x_rot = x as f32 * 360.0 / 256.0;
        }
        e.on_ground = on_ground;
    }
}
