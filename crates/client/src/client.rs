//! The sans-IO client: feed it clientbound frames, inputs and ticks; it produces serverbound frames.
//!
//! The structure follows vanilla so the two can be read side by side:
//! * `handle` = a packet reaching its listener method (`ClientHandshakePacketListenerImpl`,
//!   `ClientConfigurationPacketListenerImpl`, `ClientPacketListener`).
//! * `tick` = `Minecraft.tick()`.
//! * `on_frame_received` / `run_frame` = netty delivering a packet / `Minecraft.runTick` draining
//!   `packetProcessor` (only the live driver uses these; a tape replays `handle` in recorded order).

use crate::dimensions_gen::BUILTIN_DIMENSION_TYPES;
use golem::version::{CbConfiguration, CbPlay};
use golem::wire::{Rd, Wr};
use golem_proto::cb::{CbConfigurationPacket as CC, CbLoginPacket as CL, CbPlayPacket as CP};
use golem_proto::sb::{self, SbConfigurationPacket as SC, SbHandshakePacket as SH, SbLoginPacket as SL, SbPlayPacket as SP};
use golem_proto::types::ClientInformation;
use golem_proto::{decode_clientbound, Clientbound, Serverbound, State, Version};
use crate::simworld::{SimWorld, StateTable};
use golem_math::Vec3;
use golem_sim::{Attribute, LocalPlayer, Modifier, ModifierId, Operation, Out, Relative, TeleportChange, WorldBorder};
use golem_world::Level;
use std::collections::VecDeque;

/// Who we are and how the "options screen" is set.
#[derive(Clone, Debug)]
pub struct Config {
    pub version: Version,
    /// Host name exactly as typed into the server address box (sent in the handshake).
    pub host: String,
    pub port: u16,
    pub name: String,
    pub uuid: u128,
    /// `ClientBrandRetriever.getClientModName()`.
    pub brand: String,
    pub information: ClientInformation,
    /// `options.sensitivity()` (0..=1, default 0.5) and the mouse inversion toggles.
    pub sensitivity: f64,
    pub invert_mouse_x: bool,
    pub invert_mouse_y: bool,
    pub auto_jump: bool,
    pub sprint_window: i32,
}

/// Things the I/O driver has to act on.
#[derive(Clone, Debug, PartialEq)]
pub enum NetEvent {
    /// `ClientboundLoginCompressionPacket`: switch both directions.
    SetCompression(i32),
    /// The server (or we) ended the connection; the text is the reason for humans.
    Disconnected(String),
    // Driver requests (crate::session, crate::chat). The driver must handle the events of one
    // `handle`/`tick`/`input` call in order, after writing every frame that call queued.
    /// `handleHello` on a server that authenticates: `POST session/minecraft/join` with the
    /// account's token, this hash as `serverId`; answer with [`Client::session_joined`].
    JoinSession { server_hash: String },
    /// Encrypt both directions (AES/CFB8, key = IV = `secret`) from the next byte on: the
    /// `ServerboundKeyPacket` queued just before this event is the last plaintext frame.
    EnableEncryption { secret: [u8; 16] },
    /// `ProfileKeyPairManager.prepareKeyPair()`; answer with `client.chat.key_pair_ready(..)`.
    PrepareKeyPair,
    /// Download these server resource packs (verify `sha1` when given); answer with
    /// [`Client::resource_packs_downloaded`].
    DownloadResourcePacks { request: u64, packs: Vec<crate::session::PackDownload> },
    /// The pack set changed and would be reloaded now; answer with
    /// [`Client::resource_packs_reloaded`] (a headless driver: immediately, `true`).
    ReloadResourcePacks { request: u64, packs: Vec<u128> },
    /// `ClientboundTransferPacket`: close this connection, connect to the address and call
    /// [`Client::start_transfer`].
    Transfer { host: String, port: u16 },
}

/// `ChunkBatchSizeCalculator`.
struct ChunkBatchSizeCalculator {
    aggregated_nanos_per_chunk: f64,
    old_samples_weight: i32,
    chunk_batch_start_time: i64,
}
impl ChunkBatchSizeCalculator {
    fn new(now: i64) -> Self {
        ChunkBatchSizeCalculator { aggregated_nanos_per_chunk: 2000000.0, old_samples_weight: 1, chunk_batch_start_time: now }
    }
    fn on_batch_finished(&mut self, batch_size: i32, now: i64) {
        if batch_size > 0 {
            let batch_duration = (now - self.chunk_batch_start_time) as f64;
            let nanos_per_chunk = batch_duration / batch_size as f64;
            let lo = self.aggregated_nanos_per_chunk / 3.0;
            let hi = self.aggregated_nanos_per_chunk * 3.0;
            // Mth.clamp(double): value < min ? min : Math.min(value, max)
            let clamped = if nanos_per_chunk < lo { lo } else { nanos_per_chunk.min(hi) };
            self.aggregated_nanos_per_chunk = (self.aggregated_nanos_per_chunk * self.old_samples_weight as f64 + clamped) / (self.old_samples_weight + 1) as f64;
            self.old_samples_weight = (self.old_samples_weight + 1).min(49);
        }
    }
    fn desired_chunks_per_tick(&self) -> f32 {
        (7000000.0 / self.aggregated_nanos_per_chunk) as f32
    }
}

/// `LevelLoadTracker.ClientState`.
#[derive(Clone, Copy, PartialEq, Debug)]
enum LoadState {
    WaitingForServer { timeout_after_ms: i64 },
    WaitingForPlayerChunk { timeout_after_ms: i64, player_section_ready: bool },
    Ready,
}

pub struct Play {
    pub level: Level,
    pub player: LocalPlayer,
    /// Our entity id (`ClientboundLoginPacket.playerId`).
    pub player_id: i32,
    pub border: WorldBorder,
    load: Option<LoadState>,
    client_loaded: bool,
}

impl Play {
    /// A loaded play state around `level` and `player` (interaction golden replays).
    #[cfg(test)]
    pub(crate) fn for_tests(level: Level, player: LocalPlayer) -> Play {
        Play { level, player, player_id: 1, border: WorldBorder::default_border(), load: None, client_loaded: true }
    }
}

struct DimType {
    name: String,
    min_y: i32,
    height: i32,
    /// `DimensionType.hasSkyLight()` (the client level's light engine has a sky engine)
    has_skylight: bool,
}

pub struct Client {
    pub cfg: Config,
    pub(crate) v: Version,
    pub(crate) state: State,
    /// Serverbound frames (varint id + body) in send order.
    out: VecDeque<Vec<u8>>,
    /// `MouseHandler.turnPlayer` already ran in the current frame (an `InputEvent::Turn`).
    turned_this_frame: bool,
    pub net_events: Vec<NetEvent>,
    /// `Util.getNanos()`, supplied by the driver.
    now_nanos: i64,
    /// Frames waiting for the main thread (`PacketProcessor.packetsToBeHandled`).
    main_queue: VecDeque<Vec<u8>>,
    in_bundle: bool,
    bundle: Vec<Vec<u8>>,
    /// A terminal packet (protocol switch) is waiting for the main thread: vanilla's pipeline
    /// decodes nothing further until its handler has installed the next protocol.
    inbound_paused: bool,
    // Configuration results.
    dimension_types: Vec<DimType>,
    biome_count: usize,
    pub play: Option<Play>,
    /// `ClientPacketListener.chunkBatchSizeCalculator`: lives in the listener, which exists from
    /// the end of configuration; chunk batches are handled on the netty thread and can arrive
    /// before the main thread has handled the login packet.
    batch: ChunkBatchSizeCalculator,
    /// `KeyMapping.isDown()` of the movement keys, as `KeyboardInput.tick` reads them.
    pub keys: golem_sim::Input,
    pub entities: crate::entities::State,
    pub interact: crate::interact::State,
    pub inventory: crate::inventory::State,
    pub chat: crate::chat::State,
    /// Login, configuration, cookies, resource packs, transfers.
    pub session: crate::session::State,
    /// Registries the server synchronised and the current tags (see crate::registry).
    pub registries: crate::registry::Registries,
    pub tags: crate::registry::Tags,
    /// `localGameProfile.id()`: the profile id the server confirmed in `login_finished`.
    pub profile_id: u128,
    /// Count of frames we could not decode (a real client would disconnect).
    pub decode_errors: u64,
    pub last_decode_error: Option<String>,
}

fn sim_ver(v: Version) -> golem_sim::Ver {
    match v {
        Version::V26_1 => golem_sim::Ver::V26_1,
        Version::V26_2 => golem_sim::Ver::V26_2,
        Version::V26_3 => golem_sim::Ver::V26_3,
    }
}

fn sim_game_mode_id(id: i32) -> golem_sim::GameMode {
    match id {
        1 => golem_sim::GameMode::Creative,
        2 => golem_sim::GameMode::Adventure,
        3 => golem_sim::GameMode::Spectator,
        _ => golem_sim::GameMode::Survival,
    }
}

fn sim_game_mode(g: golem_proto::types::GameMode) -> golem_sim::GameMode {
    sim_game_mode_id(g as i32)
}

fn ceil_log2(n: usize) -> u8 {
    if n <= 1 {
        0
    } else {
        (usize::BITS - (n - 1).leading_zeros()) as u8
    }
}

impl Client {
    pub fn new(cfg: Config) -> Client {
        let v = cfg.version;
        Client {
            cfg,
            v,
            state: State::Handshake,
            out: VecDeque::new(),
            net_events: Vec::new(),
            now_nanos: 0,
            main_queue: VecDeque::new(),
            in_bundle: false,
            bundle: Vec::new(),
            inbound_paused: false,
            dimension_types: Vec::new(),
            biome_count: 0,
            play: None,
            batch: ChunkBatchSizeCalculator::new(0),
            keys: golem_sim::Input::EMPTY,
            entities: Default::default(),
            interact: Default::default(),
            inventory: Default::default(),
            chat: Default::default(),
            session: Default::default(),
            registries: Default::default(),
            tags: Default::default(),
            profile_id: 0,
            decode_errors: 0,
            last_decode_error: None,
            turned_this_frame: false,
        }
    }

    pub fn state(&self) -> State {
        self.state
    }
    pub fn set_time_nanos(&mut self, nanos: i64) {
        self.now_nanos = nanos;
    }
    pub(crate) fn now_nanos(&self) -> i64 {
        self.now_nanos
    }
    pub(crate) fn now_millis(&self) -> i64 {
        self.now_nanos / 1_000_000
    }
    /// Next serverbound frame to put on the wire, in order.
    pub fn pop_out(&mut self) -> Option<Vec<u8>> {
        let f = self.out.pop_front();
        if self.out.is_empty() && self.out.capacity() > 64 {
            self.out.shrink_to(32);
        }
        f
    }
    pub fn pending_out(&self) -> usize {
        self.out.len()
    }

    pub(crate) fn send(&mut self, p: Serverbound) {
        let mut w = Wr::new();
        p.encode(self.v, &mut w).expect("packet exists in this version");
        self.out.push_back(w.buf);
    }

    /// `ConnectScreen.connect`: the two packets a client opens with.
    pub fn start(&mut self) {
        self.send(Serverbound::Handshake(SH::Intention(sb::Intention {
            protocol_version: self.v.protocol(),
            host_name: self.cfg.host.clone(),
            port: self.cfg.port as i32,
            intention: if self.session.transferred { sb::ClientIntent::Transfer } else { sb::ClientIntent::Login },
        })));
        self.state = State::Login;
        self.send(Serverbound::Login(SL::Hello(sb::Hello { name: self.cfg.name.clone(), profile_id: self.cfg.uuid })));
    }

    /// Forget everything tied to the current connection (a transfer reconnects with the same
    /// `Client`): protocol state, level, registries, tags. Cookies and chat history stay.
    pub(crate) fn reset_connection(&mut self) {
        self.state = State::Handshake;
        self.out.clear();
        self.main_queue.clear();
        self.in_bundle = false;
        self.bundle.clear();
        self.inbound_paused = false;
        self.dimension_types.clear();
        self.biome_count = 0;
        self.play = None;
        self.registries.clear();
        self.tags.clear();
    }

    /// The per-state movement table under this connection's block tags.
    pub fn state_table(&self) -> &StateTable {
        self.tags.state_table(self.v)
    }

    // ───────────────────────── live-mode packet scheduling ─────────────────────────

    /// Does vanilla run this packet's handler on the netty thread (no `ensureRunningOnSameThread`)?
    fn handled_off_thread(&self, frame: &[u8]) -> bool {
        let mut r = Rd::new(frame);
        let Ok(id) = r.varint() else { return false };
        match self.state {
            State::Login => true,
            State::Configuration => matches!(
                CbConfiguration::from_id(self.v.idx(), id),
                Some(CbConfiguration::KeepAlive | CbConfiguration::UpdateEnabledFeatures | CbConfiguration::ResetChat | CbConfiguration::Disconnect | CbConfiguration::Transfer)
            ),
            State::Play => matches!(
                CbPlay::from_id(self.v.idx(), id),
                Some(
                    CbPlay::KeepAlive
                        | CbPlay::ChunkBatchStart
                        | CbPlay::ChunkBatchFinished
                        | CbPlay::PongResponse
                        | CbPlay::DebugSample
                        | CbPlay::LowDiskSpaceWarning
                        | CbPlay::PlayerCombatEnter
                        | CbPlay::PlayerCombatEnd
                        | CbPlay::Disconnect
                        | CbPlay::Transfer
                )
            ),
            _ => false,
        }
    }

    /// A frame arrived from the socket (netty thread in vanilla).
    pub fn on_frame_received(&mut self, frame: &[u8]) {
        if self.state == State::Play {
            // `PacketBundlePacker`: everything between two delimiters becomes one main-thread task.
            let is_delim = frame.len() == 1 && CbPlay::BundleDelimiter.id(self.v.idx()) == Some(frame[0] as i32);
            if is_delim {
                if self.in_bundle {
                    self.in_bundle = false;
                    self.main_queue.extend(self.bundle.drain(..));
                } else {
                    self.in_bundle = true;
                }
                return;
            }
            if self.in_bundle {
                self.bundle.push(frame.to_vec());
                return;
            }
        }
        if self.inbound_paused {
            self.main_queue.push_back(frame.to_vec());
        } else if self.handled_off_thread(frame) {
            self.handle(frame);
        } else {
            if self.is_terminal(frame) {
                self.inbound_paused = true;
            }
            self.main_queue.push_back(frame.to_vec());
        }
    }

    /// `Packet.isTerminal()` for packets handled on the main thread.
    fn is_terminal(&self, frame: &[u8]) -> bool {
        let id = frame.first().copied().unwrap_or(0xff) as i32;
        match self.state {
            State::Configuration => CbConfiguration::FinishConfiguration.id(self.v.idx()) == Some(id),
            State::Play => CbPlay::StartConfiguration.id(self.v.idx()) == Some(id),
            _ => false,
        }
    }

    /// `Minecraft.runTick`: `packetProcessor.processQueuedPackets()`.
    pub fn run_frame(&mut self) {
        while let Some(f) = self.main_queue.pop_front() {
            if self.inbound_paused && self.is_terminal(&f) {
                self.inbound_paused = false;
                self.handle(&f);
                // Frames that queued up behind the switch are only now decoded by "netty".
                let rest: Vec<Vec<u8>> = self.main_queue.drain(..).collect();
                for r in rest {
                    self.on_frame_received(&r);
                }
                continue;
            }
            self.handle(&f);
        }
        if self.main_queue.capacity() > 128 {
            self.main_queue.shrink_to(64);
        }
        if !self.in_bundle && self.bundle.capacity() > 64 {
            self.bundle.shrink_to(32);
        }
    }

    // ───────────────────────────── packet handling ─────────────────────────────

    /// Run the listener method for one clientbound frame, now.
    pub fn handle(&mut self, frame: &[u8]) {
        let p = match decode_clientbound(self.state, self.v, frame) {
            Ok(p) => p,
            Err(e) => {
                self.decode_errors += 1;
                self.last_decode_error = Some(format!("{:?}: {e}", self.state));
                return;
            }
        };
        match p {
            Clientbound::Login(p) => self.handle_login(p),
            Clientbound::Configuration(p) => self.handle_configuration(p),
            Clientbound::Play(p) => self.handle_play(p),
            _ => {}
        }
    }

    fn handle_login(&mut self, p: CL) {
        crate::session::handle_login(self, p);
    }

    fn handle_configuration(&mut self, p: CC) {
        // Everything the configuration listener answers or stores (crate::session); the core
        // keeps what it needs from the registries and performs the protocol switch.
        crate::session::handle_configuration(self, &p);
        match p {
            CC::RegistryData(p) => {
                let reg = p.registry.strip_prefix("minecraft:").unwrap_or(&p.registry).to_owned();
                if reg == "dimension_type" {
                    self.dimension_types.clear();
                    for e in &p.entries {
                        let (mut min_y, mut height, mut has_skylight) = (None, None, None);
                        if let Some(t) = &e.data {
                            min_y = t.get("min_y").and_then(|t| t.as_i64()).map(|v| v as i32);
                            height = t.get("height").and_then(|t| t.as_i64()).map(|v| v as i32);
                            has_skylight = t.get("has_skylight").and_then(|t| t.as_i64()).map(|v| v != 0);
                        }
                        // the built-in types without data: only the nether and the end have no sky light
                        let has_skylight = has_skylight.unwrap_or(e.id != "minecraft:the_nether" && e.id != "minecraft:the_end");
                        if min_y.is_none() || height.is_none() {
                            if let Some(b) = BUILTIN_DIMENSION_TYPES[self.v.idx()].iter().find(|b| b.0 == e.id) {
                                min_y = Some(b.1);
                                height = Some(b.2);
                            }
                        }
                        self.dimension_types.push(DimType { name: e.id.clone(), min_y: min_y.unwrap_or(-64), height: height.unwrap_or(384), has_skylight });
                    }
                } else if reg == "worldgen/biome" {
                    self.biome_count = p.entries.len();
                }
            }
            CC::FinishConfiguration(_) => {
                self.send(Serverbound::Configuration(SC::FinishConfiguration(sb::FinishConfiguration {})));
                self.state = State::Play;
                self.batch = ChunkBatchSizeCalculator::new(self.now_nanos);
                crate::chat::on_enter_play(self);
            }
            _ => {}
        }
    }

    fn handle_play(&mut self, p: CP) {
        crate::entities::on_packet(self, &p);
        crate::inventory::on_packet(self, &p);
        crate::chat::on_packet(self, &p);
        crate::session::on_play_packet(self, &p);
        crate::interact::on_packet(self, &p);
        match p {
            CP::KeepAlive(p) => self.send(Serverbound::Play(SP::KeepAlive(sb::KeepAlive { id: p.id }))),
            CP::Ping(p) => self.send(Serverbound::Play(SP::Pong(sb::Pong { id: p.id }))),
            CP::Disconnect(p) => self.net_events.push(NetEvent::Disconnected(format!("{:?}", p.reason))),
            CP::Login(p) => {
                // handleLogin
                let dt = self.dimension_types.get(p.spawn_info.dimension_type as usize);
                let (min_y, height) = dt.map(|d| (d.min_y, d.height)).unwrap_or((-64, 384));
                let data = golem::data::get(self.v);
                let air = data.default_state("minecraft:air").unwrap_or(0) as u16;
                let void_air = data.default_state("minecraft:void_air").unwrap_or(air as u32) as u16;
                let level = Level::new(min_y, height, ceil_log2(data.states().len()), ceil_log2(self.biome_count), air, void_air);
                let mut player = LocalPlayer::new(sim_ver(self.v));
                player.options.auto_jump = self.cfg.auto_jump;
                player.options.sprint_window = self.cfg.sprint_window;
                player.set_y_rot(-180.0);
                player.set_game_mode_both(sim_game_mode(p.spawn_info.game_type));
                // Entity.resetPos(): no level-specific spawn on the client; position stays (0,0,0)
                // until the server's first teleport.
                self.play = Some(Play {
                    level,
                    player,
                    player_id: p.player_id,
                    border: WorldBorder::default_border(),
                    load: Some(LoadState::WaitingForServer { timeout_after_ms: self.now_millis() + 30_000 }),
                    client_loaded: false,
                });
            }
            CP::Respawn(p) => {
                // handleRespawn (the entity store side is in crate::entities, which ran first)
                let timeout_after_ms = self.now_millis() + 30_000;
                let Some(pl) = &mut self.play else { return };
                if self.entities.respawn_changed_dimension {
                    // a new ClientLevel (and with it a new world border)
                    let dt = self.dimension_types.get(p.spawn_info.dimension_type as usize);
                    let (min_y, height) = dt.map(|d| (d.min_y, d.height)).unwrap_or((-64, 384));
                    let data = golem::data::get(self.v);
                    let air = data.default_state("minecraft:air").unwrap_or(0) as u16;
                    let void_air = data.default_state("minecraft:void_air").unwrap_or(air as u32) as u16;
                    pl.level = Level::new(min_y, height, ceil_log2(data.states().len()), ceil_log2(self.biome_count), air, void_air);
                    pl.border = WorldBorder::default_border();
                }
                let world = SimWorld { level: &pl.level, table: self.tags.state_table(self.v), border: &pl.border, block_shapes: Some(&self.interact.block_entities.shapes) };
                let keep_entity_data = p.data_to_keep & 2 != 0;
                let keep_attribute_modifiers = p.data_to_keep & 1 != 0;
                pl.player = pl.player.respawn(&world, keep_entity_data, keep_attribute_modifiers, sim_game_mode(p.spawn_info.game_type));
                // setClientLoaded(false); startWaitingForNewLevel(...)
                pl.client_loaded = false;
                pl.load = Some(LoadState::WaitingForServer { timeout_after_ms });
            }
            CP::ChunkBatchStart(_) => self.batch.chunk_batch_start_time = self.now_nanos,
            CP::ChunkBatchFinished(p) => {
                self.batch.on_batch_finished(p.batch_size, self.now_nanos);
                let d = self.batch.desired_chunks_per_tick();
                self.send(Serverbound::Play(SP::ChunkBatchReceived(sb::ChunkBatchReceived { desired_chunks_per_tick: d })));
            }
            CP::LevelChunkWithLight(p) => {
                if let Some(pl) = &mut self.play {
                    if pl.level.load_chunk(p.x, p.z, p.data).is_err() {
                        self.decode_errors += 1;
                        self.last_decode_error = Some(format!("chunk {},{} sections", p.x, p.z));
                    } else {
                        // LevelChunk.replaceWithPacketData → initializeLightSources
                        crate::interact::light::on_chunk_loaded(self, p.x, p.z);
                    }
                }
            }
            CP::ForgetLevelChunk(p) => {
                if let Some(pl) = &mut self.play {
                    pl.level.unload_chunk(p.pos.x, p.pos.z);
                }
            }
            CP::BlockUpdate(p) => {
                // level.setServerVerifiedBlockState(pos, state, 19) (applied by crate::interact)
                crate::interact::set_server_verified_block_state(self, p.pos.x, p.pos.y, p.pos.z, p.block_state as u16);
            }
            CP::SectionBlocksUpdate(p) => {
                let (sx, sy, sz) = (p.section_pos.x, p.section_pos.y, p.section_pos.z);
                for (x, y, z, st) in p.iter() {
                    let (bx, by, bz) = ((sx << 4) + x as i32, (sy << 4) + y as i32, (sz << 4) + z as i32);
                    crate::interact::set_server_verified_block_state(self, bx, by, bz, st as u16);
                }
            }
            CP::GameEvent(p) => {
                // CHANGE_GAME_MODE
                if p.event == 3 {
                    if let Some(pl) = &mut self.play {
                        pl.player.set_game_mode(sim_game_mode_id(p.param as i32));
                    }
                }
                // LEVEL_CHUNKS_LOAD_START
                if p.event == 13 {
                    if let Some(pl) = &mut self.play {
                        if let Some(LoadState::WaitingForServer { timeout_after_ms }) = pl.load {
                            pl.load = Some(LoadState::WaitingForPlayerChunk { timeout_after_ms, player_section_ready: false });
                        }
                    }
                }
            }
            CP::PlayerPosition(p) => {
                // handleMovePlayer
                let Some(pl) = &mut self.play else { return };
                let c = &p.change;
                let change = TeleportChange {
                    position: Vec3::new(c.position.x, c.position.y, c.position.z),
                    delta_movement: Vec3::new(c.delta_movement.x, c.delta_movement.y, c.delta_movement.z),
                    y_rot: c.y_rot,
                    x_rot: c.x_rot,
                };
                pl.player.handle_move_player(p.id, change, Relative(p.relatives as u32));
                self.flush_player_out();
                crate::interact::after_move_player(self);
            }
            CP::PlayerAbilities(p) => {
                let Some(pl) = &mut self.play else { return };
                let f = p.flags;
                pl.player.handle_player_abilities(f & 1 != 0, f & 2 != 0, f & 4 != 0, f & 8 != 0, p.flying_speed, p.walking_speed);
            }
            CP::UpdateAttributes(p) => {
                let Some(pl) = &mut self.play else { return };
                if p.entity_id != pl.player_id {
                    return;
                }
                let data = golem::data::get(self.v);
                for a in &p.attributes {
                    let Some(name) = data.registry_name("attribute", a.attribute as u32) else { continue };
                    let Some(attr) = Attribute::from_path(name.strip_prefix("minecraft:").unwrap_or(name)) else { continue };
                    let mods: Vec<Modifier> = a
                        .modifiers
                        .iter()
                        .map(|m| Modifier {
                            id: ModifierId::parse(&m.id),
                            amount: m.amount,
                            operation: match m.operation {
                                1 => Operation::AddMultipliedBase,
                                2 => Operation::AddMultipliedTotal,
                                _ => Operation::AddValue,
                            },
                        })
                        .collect();
                    pl.player.handle_update_attribute(attr, a.base, &mods);
                }
            }
            CP::SetEntityMotion(p) => {
                let Some(pl) = &mut self.play else { return };
                if p.id == pl.player_id {
                    pl.player.handle_set_entity_motion(Vec3::new(p.movement.x, p.movement.y, p.movement.z));
                }
            }
            CP::Explode(p) => {
                // `ClientPacketListener.handleExplosion`: up to 26.2
                // `packet.playerKnockback().ifPresent(minecraft.player::addDeltaMovement)`; 26.3
                // `ifPresent(minecraft.player::pushFromExplosion)` = `Entity.push(impulse)`. Both add
                // the impulse to the delta movement when it is finite (sound/particles: render only).
                let Some(pl) = &mut self.play else { return };
                if let Some(k) = &p.player_knockback {
                    if self.v >= Version::V26_3 {
                        pl.player.push(k.x, k.y, k.z);
                    } else {
                        pl.player.handle_explosion_knockback(Vec3::new(k.x, k.y, k.z));
                    }
                }
            }
            CP::SetHealth(p) => {
                if let Some(pl) = &mut self.play {
                    pl.player.handle_set_health(p.health, p.food);
                }
            }
            CP::StartConfiguration(_) => {
                self.send(Serverbound::Play(SP::ConfigurationAcknowledged(sb::ConfigurationAcknowledged {})));
                self.state = State::Configuration;
                self.play = None;
            }
            _ => {}
        }
    }

    // ───────────────────────────── external, non-deterministic inputs ─────────────────────────────

    /// The renderer finished compiling the chunk section the player stands in
    /// (`LevelLoadTracker.getPlayerCompiledSectionCallback`). A real client reaches this a few
    /// frames after the chunk arrives; the moment is not a function of the packet stream.
    pub fn player_section_compiled(&mut self) {
        if let Some(pl) = &mut self.play {
            if let Some(LoadState::WaitingForPlayerChunk { player_section_ready, .. }) = &mut pl.load {
                *player_section_ready = true;
            }
        }
    }

    /// Is the client waiting for the player's section (`LevelLoadTracker.WaitingForPlayerChunk`,
    /// entered on `game_event` 13)? The real client's compile delay runs from here or from the
    /// player's chunk arriving, whichever is later.
    pub fn waiting_for_player_section(&self) -> bool {
        matches!(self.play.as_ref().and_then(|p| p.load.as_ref()), Some(LoadState::WaitingForPlayerChunk { .. }))
    }

    // ───────────────────────────── ticking ─────────────────────────────

    /// `Minecraft.tick()`.
    pub fn tick(&mut self) {
        if self.state != State::Play || self.play.is_none() {
            return;
        }
        // level.tickRateManager().tick()
        crate::entities::tick_rate_tick(self);
        // gameMode.tick(): ensureHasSentCarriedItem, then Connection.tick() -> ClientPacketListener.tick()
        crate::interact::tick_game_mode(self);
        crate::chat::tick(self);
        self.listener_tick();
        // pick(1.0F); gui.tick(); handleKeybinds()
        crate::inventory::tick_screen(self);
        crate::interact::tick_keybinds(self);
        // level.tickEntities()
        crate::entities::tick_entities(self);
        // level.tickBlockEntities()
        crate::interact::block_entities::tick(self);
        // 26.3: tickBlockEntities(); player.sendChanges() (earlier versions send from LocalPlayer.tick)
        if let Some(pl) = &mut self.play {
            pl.player.send_changes();
        }
        self.flush_player_out();
        self.send(Serverbound::Play(SP::ClientTickEnd(sb::ClientTickEnd {})));
    }

    /// `LocalPlayer.tick()` inside `ClientLevel.tickEntities()`.
    pub(crate) fn tick_player(&mut self) {
        self.prepare_player_tick();
        if let Some(pl) = &mut self.play {
            let world = crate::entities::world::EntityWorld {
                base: SimWorld { level: &pl.level, table: self.tags.state_table(self.v), border: &pl.border, block_shapes: Some(&self.interact.block_entities.shapes) },
                st: &self.entities,
                source: self.entities.player,
            };
            // ClientLevel.tickNonPassenger(player); on 26.3 Client::tick sends the changes later
            pl.player.tick_non_passenger(&world);
        }
        self.flush_player_out();
    }

    /// What runs right before every `LocalPlayer.tick()`, also the riding one inside
    /// `tickPassenger` (crates/client/src/entities/tick.rs).
    pub(crate) fn prepare_player_tick(&mut self) {
        crate::interact::before_player_tick(self);
        if let Some(pl) = &mut self.play {
            pl.player.client_loaded = pl.client_loaded;
            pl.player.keys = self.keys;
        }
    }

    /// Feed one input event (see [`crate::input::InputEvent`]).
    pub fn input(&mut self, ev: &crate::input::InputEvent) -> bool {
        use crate::input::InputEvent as E;
        match ev {
            E::Turn { .. } => self.turned_this_frame = true,
            E::Frame => {
                // Minecraft.runTick after the ticks: ClientLevel.update() (the light engine)
                crate::interact::light::update(self);
                self.end_of_frame_turn()
            }
            _ => {}
        }
        if crate::interact::on_input(self, ev) || crate::inventory::on_input(self, ev) || crate::chat::on_input(self, ev) || crate::entities::on_input(self, ev) {
            return true;
        }
        match ev {
            // Keys and mouse buttons: the KeyMapping model in `crate::interact` (which also keeps
            // `self.keys`, the movement keys, up to date).
            // `scoping` on a tape is what the game saw; golem derives it (`Player.isScoping`)
            E::Turn { dx, dy, smooth_camera: false, .. } => {
                self.turn(*dx, *dy);
                true
            }
            E::Focus { .. } => true,
            _ => false,
        }
    }

    /// `ClientPacketListener.tick()`: level-load tracking and `notifyPlayerLoaded`.
    fn listener_tick(&mut self) {
        let now_ms = self.now_millis();
        let Some(pl) = &mut self.play else { return };
        if let Some(LoadState::WaitingForPlayerChunk { timeout_after_ms, player_section_ready }) = pl.load {
            // isReady(): out-of-world / spectator / dead players count as ready; that needs entity
            // state from the sim and is added with it.
            if now_ms > timeout_after_ms || player_section_ready {
                pl.load = Some(LoadState::Ready);
            }
        }
        if pl.load == Some(LoadState::Ready) {
            pl.load = None;
            if !pl.client_loaded {
                pl.client_loaded = true;
                self.send(Serverbound::Play(SP::PlayerLoaded(sb::PlayerLoaded {})));
            }
        }
    }

    /// `MouseHandler.handleAccumulatedMovement()` calls `turnPlayer` every frame while the window
    /// is active and the mouse grabbed, also with nothing accumulated. Tapes (and drivers) only
    /// carry the frames that moved the mouse, so the others are a `turn(0, 0)` here: harmless on
    /// foot, but a boat passenger's `onPassengerTurned` → `clampRotation` re-rounds its yaw.
    fn end_of_frame_turn(&mut self) {
        let turned = std::mem::replace(&mut self.turned_this_frame, false);
        if turned || !self.interact.window_active || !self.interact.mouse_grabbed {
            return;
        }
        if let Some(pl) = &mut self.play {
            pl.player.turn(0.0, 0.0);
        }
    }

    /// `MouseHandler.turnPlayer`: apply accumulated raw mouse movement (once per frame in vanilla).
    pub fn turn(&mut self, dx: f64, dy: f64) {
        let scoping = crate::interact::is_scoping(self);
        let Some(pl) = &mut self.play else { return };
        let (xo, yo) = if scoping {
            golem_sim::input::mouse_turn_deltas_scoping(self.cfg.sensitivity, dx, dy)
        } else {
            golem_sim::input::mouse_turn_deltas(self.cfg.sensitivity, dx, dy)
        };
        let (ix, iy) = (if self.cfg.invert_mouse_x { -1.0 } else { 1.0 }, if self.cfg.invert_mouse_y { -1.0 } else { 1.0 });
        pl.player.turn(xo * ix, yo * iy);
    }

    /// Send what the simulation queued, in order.
    pub(crate) fn flush_player_out(&mut self) {
        let Some(pl) = &mut self.play else { return };
        let outs: Vec<Out> = pl.player.out.drain(..).collect();
        let id = pl.player_id;
        let fl = |g: bool, h: bool| (g as u8) | ((h as u8) << 1);
        for o in outs {
            let p = match o {
                Out::MovePos { x, y, z, on_ground, horizontal_collision } => SP::MovePlayerPos(sb::MovePlayerPos { x, y, z, flags: fl(on_ground, horizontal_collision) }),
                Out::MovePosRot { x, y, z, y_rot, x_rot, on_ground, horizontal_collision } => SP::MovePlayerPosRot(sb::MovePlayerPosRot { x, y, z, y_rot, x_rot, flags: fl(on_ground, horizontal_collision) }),
                Out::MoveRot { y_rot, x_rot, on_ground, horizontal_collision } => SP::MovePlayerRot(sb::MovePlayerRot { y_rot, x_rot, flags: fl(on_ground, horizontal_collision) }),
                Out::MoveStatusOnly { on_ground, horizontal_collision } => SP::MovePlayerStatusOnly(sb::MovePlayerStatusOnly { flags: fl(on_ground, horizontal_collision) }),
                Out::PlayerInput(i) => SP::PlayerInput(sb::PlayerInput { flags: i.to_flags() }),
                Out::PlayerCommand { action, data } => SP::PlayerCommand(sb::PlayerCommand {
                    id,
                    action: match action {
                        golem_sim::PlayerCommand::StopSleeping => sb::PlayerCommandAction::StopSleeping,
                        golem_sim::PlayerCommand::StartSprinting => sb::PlayerCommandAction::StartSprinting,
                        golem_sim::PlayerCommand::StopSprinting => sb::PlayerCommandAction::StopSprinting,
                        golem_sim::PlayerCommand::StartRidingJump => sb::PlayerCommandAction::StartRidingJump,
                        golem_sim::PlayerCommand::StopRidingJump => sb::PlayerCommandAction::StopRidingJump,
                        golem_sim::PlayerCommand::OpenInventory => sb::PlayerCommandAction::OpenInventory,
                        golem_sim::PlayerCommand::StartFallFlying => sb::PlayerCommandAction::StartFallFlying,
                    },
                    data,
                }),
                Out::AcceptTeleportation { id } => SP::AcceptTeleportation(sb::AcceptTeleportation { id, x: 0.0, y: 0.0, z: 0.0, y_rot: 0.0, x_rot: 0.0 }),
                Out::AcceptTeleportationAt { id, x, y, z, y_rot, x_rot } => SP::AcceptTeleportation(sb::AcceptTeleportation { id, x, y, z, y_rot, x_rot }),
                Out::PlayerAbilities { flying } => SP::PlayerAbilities(sb::PlayerAbilities { flags: if flying { 2 } else { 0 } }),
                Out::MoveVehicle { x, y, z, y_rot, x_rot, on_ground } => SP::MoveVehicle(sb::MoveVehicle { position: golem_proto::types::Vec3 { x, y, z }, y_rot, x_rot, on_ground }),
                Out::PaddleBoat { left, right } => SP::PaddleBoat(sb::PaddleBoat { left, right }),
            };
            self.send(Serverbound::Play(p));
        }
    }

    /// `DimensionType.hasSkyLight()` of a `dimension_type` registry entry (true when unknown).
    pub(crate) fn dimension_has_skylight(&self, dimension_type: i32) -> bool {
        self.dimension_types.get(dimension_type as usize).map(|d| d.has_skylight).unwrap_or(true)
    }

    pub fn client_loaded(&self) -> bool {
        self.play.as_ref().map(|p| p.client_loaded).unwrap_or(false)
    }
}
