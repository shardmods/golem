//! One bot: a socket, the byte pipeline, the sans-IO `Client`, and the clocks that decide when
//! the client's frames and ticks happen. Owned by exactly one shard thread.
//!
//! The mapping to vanilla's two threads:
//! * `on_readable` is the netty event loop: bytes are framed and handed to
//!   `Client::on_frame_received`, which runs netty-thread handlers at once (keep-alive and
//!   chunk-batch replies leave immediately) and queues everything else.
//! * `frame` is one pass of `Minecraft.runTick`: read the clock, drain the queue, run the ticks
//!   the 20 Hz timer owes, apply the frame's mouse movement, "render".
//!
//! See TIMING.md for every modelled quantity.

use crate::actions::Runner;
use crate::mouse::MousePlan;
use crate::observe::{Observer, Peek, Seen};
use crate::shard::ShardHandle;
use crate::timing::{DeltaTimer, FrameModel, Rng};
use golem::net::{Inbound, Outbound};
use golem::version::{CbConfiguration, CbLogin, CbPlay};
use golem_client::input::InputEvent;
use golem_client::{Client, Config, NetEvent};
use golem_proto::types::{ChatVisibility, ClientInformation, HumanoidArm, ParticleStatus};
use golem_proto::{State, Version};
use std::collections::VecDeque;
use std::io::{ErrorKind, Read, Write};
use std::net::SocketAddr;
use std::sync::Arc;
use crate::requests::Account;

pub type BotId = u64;

/// How outbound packets are grouped into socket writes. See TIMING.md, "Flushing".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlushMode {
    /// One `write` per packet, as netty's `writeAndFlush` per `Connection.send` does. Default.
    PerPacket,
    /// One `write` per burst (everything a frame or a read event produced). Fewer syscalls;
    /// a server could tell the difference only by how packets share TCP segments.
    PerBurst,
}

/// Where the time between `chunk_batch_start` and `chunk_batch_finished` comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChunkCost {
    /// At least the modelled per-chunk decode cost of a real client (default).
    Modelled,
    /// Whatever golem really took (microseconds per chunk: asks the server for its maximum rate).
    Measured,
}

/// When the renderer reports the player's chunk section compiled, which lets the client send
/// `player_loaded` and leave the loading screen (TIMING.md, "player_loaded"). On a real client
/// that is real time spent on the render thread, independent of golem's frame rate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SectionCompile {
    /// A delay drawn per join from the distribution measured on real-client tapes (log-normal,
    /// median 610 ms, sigma 0.652; 354 joins on 26.1.2, 26.2 and 26.3), never below `floor_ms`.
    /// Seeded from the bot's seed, so a bot's joins repeat run to run.
    Measured { floor_ms: u32 },
    /// Always this many milliseconds (a per-bot override).
    Fixed { ms: u32 },
    /// In the first frame that has the chunk. For tests and benchmarks only: a server can see it
    /// (`player_loaded` 1-2 ticks after the chunk, faster than any recorded client; GrimAC answers
    /// the bot's first moves with resyncs when it beats Grim's transaction for the chunk).
    Immediate,
}

impl SectionCompile {
    /// The measured minimum delay, the default floor.
    pub const MEASURED_FLOOR_MS: u32 = 138;
    /// Log-normal fit of the measured delays (`tools/load_delay_fit.py`).
    pub const MEASURED_MEDIAN_MS: f64 = 610.3;
    pub const MEASURED_SIGMA: f64 = 0.652;
}

impl SectionCompile {
    /// The delay for one join, in milliseconds.
    pub fn sample_ms(&self, rng: &mut Rng) -> f64 {
        match *self {
            SectionCompile::Immediate => 0.0,
            SectionCompile::Fixed { ms } => ms as f64,
            SectionCompile::Measured { floor_ms } => rng.lognormal(SectionCompile::MEASURED_MEDIAN_MS, SectionCompile::MEASURED_SIGMA).max(floor_ms as f64),
        }
    }
}

impl Default for SectionCompile {
    fn default() -> SectionCompile {
        SectionCompile::Measured { floor_ms: SectionCompile::MEASURED_FLOOR_MS }
    }
}

#[derive(Clone, Debug)]
pub struct BotConfig {
    pub name: String,
    /// Host exactly as a player would type it.
    pub host: String,
    /// What the handshake carries: `Runtime::spawn` fills it as vanilla would
    /// (`requests::vanilla_handshake_host`: an IP literal becomes its reverse-DNS name).
    /// `None`: `host` as given.
    pub handshake_host: Option<String>,
    /// The handshake's port (an SRV redirect changes it); `None`: `port`.
    pub handshake_port: Option<u16>,
    /// How transfers are resolved; `Runtime::spawn` fills it.
    pub resolver: Option<Arc<crate::resolve::Resolver>>,
    /// Opens connections instead of TCP (tests: a socket pair to a scripted server).
    pub connector: Option<crate::stream::Connector>,
    /// Window size in screen pixels and GUI scale (where screens lay out their slots, and what
    /// cursor positions mean); `None`: 640x480 at scale 2, the lab client's.
    pub window: Option<(i32, i32, i32)>,
    pub port: u16,
    /// Resolved address; `Runtime::spawn` fills it from `host`/`port` when `None`.
    pub addr: Option<SocketAddr>,
    pub version: Version,
    /// `None`: the offline-mode UUID of `name`.
    pub uuid: Option<u128>,
    pub view_distance: u8,
    pub brand: String,
    /// `options.sensitivity` (0..=1).
    pub sensitivity: f64,
    /// `None`: an ordinary player's frame rate picked from the seed.
    pub frame: Option<FrameModel>,
    /// When `player_loaded` becomes possible after the player's chunk arrives.
    pub section_compile: SectionCompile,
    /// 0: derived from the name.
    pub seed: u64,
    pub flush: FlushMode,
    pub chunk_cost: ChunkCost,
    /// Keep a table of other entities for `entities()` queries.
    pub track_entities: bool,
    /// Reconnect this long after a disconnect.
    pub reconnect_after_ms: Option<u64>,
    pub information: Option<ClientInformation>,
    pub auto_jump: bool,
    /// Log in with this account (online-mode servers, signed chat). `None`: an offline launch.
    pub account: Option<Arc<Account>>,
    /// The connection-setup choices (`ServerData`: pack policy, LAN); `None`: the defaults.
    pub session: Option<golem_client::session::Options>,
}

impl BotConfig {
    pub fn new(name: &str, host: &str, port: u16, version: Version) -> BotConfig {
        BotConfig {
            name: name.to_owned(),
            host: host.to_owned(),
            handshake_host: None,
            handshake_port: None,
            resolver: None,
            connector: None,
            window: None,
            port,
            addr: None,
            version,
            uuid: None,
            view_distance: 12,
            brand: "vanilla".into(),
            sensitivity: 0.5,
            frame: None,
            section_compile: SectionCompile::default(),
            seed: 0,
            flush: FlushMode::PerPacket,
            chunk_cost: ChunkCost::Modelled,
            track_entities: true,
            reconnect_after_ms: None,
            information: None,
            auto_jump: false,
            account: None,
            session: None,
        }
    }
    fn new_client(&self) -> Client {
        let mut c = Client::new(self.client_config());
        if let Some(o) = &self.session {
            c.session.options = o.clone();
        }
        if let Some((w, h, scale)) = self.window {
            // Window.setGuiScale: the scaled size rounds up.
            let s = scale.max(1);
            let up = |n: i32| n / s + (n % s != 0) as i32;
            c.inventory.window = golem_client::inventory::Window { screen_width: w, screen_height: h, gui_width: up(w), gui_height: up(h) };
        }
        c
    }
    fn client_config(&self) -> Config {
        Config {
            version: self.version,
            host: self.handshake_host.clone().unwrap_or_else(|| self.host.clone()),
            port: self.handshake_port.unwrap_or(self.port),
            name: self.name.clone(),
            uuid: self.uuid.unwrap_or_else(|| golem_client::crypto::offline_uuid(&self.name)),
            brand: self.brand.clone(),
            // A fresh install's options.txt, with the render distance asked for.
            information: self.information.clone().unwrap_or(ClientInformation {
                language: "en_us".into(),
                view_distance: self.view_distance as _,
                chat_visibility: ChatVisibility::Full,
                chat_colors: true,
                model_customisation: 0x7f,
                main_hand: HumanoidArm::Right,
                text_filtering_enabled: false,
                allows_listing: true,
                particle_status: ParticleStatus::All,
            }),
            sensitivity: self.sensitivity,
            invert_mouse_x: false,
            invert_mouse_y: false,
            auto_jump: self.auto_jump,
            sprint_window: 7,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Waiting for its turn to connect (join throttle or reconnect delay).
    Idle,
    Connecting,
    Online,
    Closed,
}

impl Phase {
    pub fn name(self) -> &'static str {
        match self {
            Phase::Idle => "idle",
            Phase::Connecting => "connecting",
            Phase::Online => "online",
            Phase::Closed => "closed",
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    pub bytes_in: u64,
    pub bytes_out: u64,
    pub packets_in: u64,
    pub packets_out: u64,
    pub writes: u64,
    /// Frames that did something (ran a tick, handled packets, moved the mouse).
    pub frames_run: u64,
    /// Frames in which nothing observable could happen: only the tick timer advanced.
    pub frames_skipped: u64,
    /// Frames the shard got to more than `LATE_NS` after their time (the bot saw a stall).
    pub late_frames: u64,
    pub max_late_ns: u64,
    /// Ticks dropped by the 10-per-frame cap.
    pub dropped_ticks: u64,
    pub connects: u32,
}

/// What subscribers can be told.
#[derive(Clone, Debug)]
pub enum Event {
    /// TCP connection established; login begins.
    Connected,
    /// The server's login packet was handled: the bot has a world.
    Joined,
    /// `player_loaded` sent: the server now treats the player as present.
    Spawned,
    Disconnected { reason: String },
    /// The server sent `transfer`: this connection closed and the bot reconnects there.
    Transferring { host: String, port: u16 },
    Chat(crate::observe::ChatLine),
    Health { health: f32, food: i32 },
    Death { message: String },
    Screen(Option<crate::observe::Screen>),
    EntityAdded(i32),
    EntityRemoved(i32),
    ActionDone { id: u64, ok: bool, detail: String },
    /// A replayed script ran this on the server console (`recorded_player`: the name in it).
    ServerCommand { command: String, recorded_player: String },
    Tick(u64),
}

impl Event {
    /// Bit used in subscription masks.
    pub fn bit(&self) -> u32 {
        match self {
            Event::Connected | Event::Joined | Event::Spawned | Event::Disconnected { .. } | Event::Transferring { .. } => EV_LIFECYCLE,
            Event::Chat(_) => EV_CHAT,
            Event::Health { .. } | Event::Death { .. } => EV_HEALTH,
            Event::Screen(_) => EV_SCREEN,
            Event::EntityAdded(_) | Event::EntityRemoved(_) => EV_ENTITIES,
            Event::ActionDone { .. } | Event::ServerCommand { .. } => EV_ACTIONS,
            Event::Tick(_) => EV_TICK,
        }
    }
}
pub const EV_LIFECYCLE: u32 = 1;
pub const EV_CHAT: u32 = 2;
pub const EV_HEALTH: u32 = 4;
pub const EV_SCREEN: u32 = 8;
pub const EV_ENTITIES: u32 = 16;
pub const EV_ACTIONS: u32 = 32;
pub const EV_TICK: u32 = 64;
pub const EV_ALL_BUT_TICK: u32 = 63;

/// A condition a caller can wait for. Checked after every frame the bot runs.
pub enum Condition {
    Spawned,
    OnGround,
    /// The bot's own tick counter (ticks run in play state) reached this value.
    Tick(u64),
    /// A chat line with `seq >= after` contains this text.
    ChatContains { text: String, after: u64 },
    /// The action with this id finished.
    ActionDone(u64),
    /// No action is running or queued.
    Idle,
    Disconnected,
    /// Within `radius` blocks (horizontally) of a point.
    Near { x: f64, z: f64, radius: f64 },
    Custom(Box<dyn Fn(&BotCore) -> bool + Send>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum WaitResult {
    Met,
    TimedOut,
    /// The bot went away (disconnected or removed) before the condition was met.
    Gone(String),
}

pub(crate) struct Waiter {
    cond: Condition,
    deadline: u64,
    done: Box<dyn FnOnce(WaitResult, &BotCore) + Send>,
}

/// A frame is "late" when the shard reaches it this long after its scheduled start; the bot then
/// behaves as a real client whose previous frame overran (the frame starts now).
const LATE_NS: u64 = 2_000_000;
const MAX_WBUF: usize = 4 << 20;
const READ_BUDGET: usize = 8 << 20;

/// Per-shard things a bot borrows while it runs.
pub struct Cx<'a> {
    /// Nanoseconds since the runtime started.
    pub now: u64,
    pub rbuf: &'a mut [u8],
    pub events: &'a mut Vec<(BotId, Event)>,
    /// Is anyone subscribed to these event bits? (Avoids building events nobody reads.)
    pub wanted: u32,
}

pub struct BotCore {
    pub id: BotId,
    pub cfg: BotConfig,
    pub client: Client,
    pub obs: Observer,
    pub phase: Phase,
    pub(crate) sock: Option<crate::stream::Stream>,
    inb: Inbound,
    outb: Outbound,
    /// Protocol state of the next frame on the wire (the client's own state lags while a
    /// protocol switch waits for the main thread).
    wire_state: State,
    wbuf: Vec<u8>,
    wpos: usize,
    scratch: Vec<u8>,
    pub rng: Rng,
    pub frame: FrameModel,
    pub timer: DeltaTimer,
    pending_main: Vec<Peek>,
    /// Start of the next frame (shard clock).
    pub(crate) frame_at: u64,
    last_frame_t: u64,
    /// Offset of this client's `System.nanoTime()` from the shard clock.
    clock_off: u64,
    rx_since_frame: bool,
    pub(crate) connect_at: u64,
    connect_deadline: u64,
    inputs: VecDeque<InputEvent>,
    mouse_acc: (f64, f64),
    pub(crate) mouse_plan: Option<MousePlan>,
    pub actions: Runner,
    batch_start: u64,
    batch_virtual_ns: f64,
    /// `player_loaded` model: when the player's section counts as compiled (clock ns).
    compile: Option<u64>,
    /// Draws the section-compile delays (its own stream: independent of how many frames ran).
    compile_rng: Rng,
    was_loaded: bool,
    had_play: bool,
    /// Is the level loading screen up, as far as we told the client?
    loading_screen: bool,
    /// `ReloadResourcePacks` requests, answered at the start of the next frame.
    pending_reloads: Vec<u64>,
    /// A click on the resource pack prompt (`PackConfirmScreen`), delivered with the next frame's input.
    pending_pack_answer: Option<bool>,
    /// The client asked to transfer; acted on once the current read/frame is done.
    pending_transfer: Option<(String, u16)>,
    /// The next connection is a transfer to this host and port.
    transfer: Option<(String, u16)>,
    /// Counts connections; answers to requests of an older connection are dropped.
    conn_gen: u32,
    /// Packet trace (`GOLEM_TRACE_DIR`, for bots named in `GOLEM_TRACE_BOTS`: `*` or a comma list
    /// of names or name prefixes ending in `*`): one line per frame, epoch microseconds, direction,
    /// protocol state, packet id and length; outbound frames in full (hex).
    trace: Option<std::io::BufWriter<std::fs::File>>,
    /// Ticks run while in a world, since the last (re)connect.
    pub ticks: u64,
    pub stats: Stats,
    pub disconnect_reason: Option<String>,
    pub(crate) waiters: Vec<Waiter>,
    seen: Vec<Seen>,
    /// Wake time currently in the shard's heap for this bot.
    pub(crate) sched: u64,
    pub handle: ShardHandle,
}

fn epoch_micros() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_micros()).unwrap_or(0)
}

/// The packet trace file for this bot and connection, if `GOLEM_TRACE_DIR` asks for one.
fn open_trace(name: &str, conn: u32) -> Option<std::io::BufWriter<std::fs::File>> {
    let dir = std::env::var("GOLEM_TRACE_DIR").ok()?;
    let who = std::env::var("GOLEM_TRACE_BOTS").unwrap_or_else(|_| "*".into());
    let wanted = who.split(',').any(|w| w == "*" || w == name || w.strip_suffix('*').is_some_and(|p| name.starts_with(p)));
    if !wanted {
        return None;
    }
    let _ = std::fs::create_dir_all(&dir);
    std::fs::File::create(format!("{dir}/{name}.{conn}.trace")).ok().map(|f| std::io::BufWriter::with_capacity(1 << 16, f))
}

/// `Instant.now()` in epoch milliseconds.
pub(crate) fn wall_clock_millis() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

fn seed_of(name: &str) -> u64 {
    // FNV-1a
    let mut h = 0xcbf29ce484222325u64;
    for b in name.bytes() {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    h
}

impl BotCore {
    pub(crate) fn new(id: BotId, cfg: BotConfig, connect_at: u64, handle: ShardHandle) -> BotCore {
        let mut rng = Rng::new(if cfg.seed != 0 { cfg.seed } else { seed_of(&cfg.name) });
        let compile_rng = Rng::new((if cfg.seed != 0 { cfg.seed } else { seed_of(&cfg.name) }) ^ 0x5ec7_10ad_c0de_0001);
        let frame = cfg.frame.unwrap_or_else(|| FrameModel::ordinary(&mut rng));
        let client = cfg.new_client();
        let obs = Observer::new(cfg.version, cfg.track_entities);
        BotCore {
            id,
            client,
            obs,
            phase: Phase::Idle,
            sock: None,
            inb: Inbound::new(),
            outb: Outbound::new(),
            wire_state: State::Login,
            wbuf: Vec::new(),
            wpos: 0,
            scratch: Vec::with_capacity(512),
            frame,
            timer: DeltaTimer::new(20.0, 0),
            pending_main: Vec::new(),
            frame_at: u64::MAX,
            last_frame_t: 0,
            clock_off: 3_600_000_000_000 + rng.next_u64() % 1_000_000_000,
            rx_since_frame: false,
            connect_at,
            connect_deadline: u64::MAX,
            inputs: VecDeque::new(),
            mouse_acc: (0.0, 0.0),
            mouse_plan: None,
            actions: Runner::default(),
            batch_start: 0,
            batch_virtual_ns: 0.0,
            compile: None,
            compile_rng,
            was_loaded: false,
            had_play: false,
            loading_screen: true,
            pending_reloads: Vec::new(),
            pending_pack_answer: None,
            pending_transfer: None,
            transfer: None,
            conn_gen: 0,
            trace: None,
            ticks: 0,
            stats: Stats::default(),
            disconnect_reason: None,
            waiters: Vec::new(),
            seen: Vec::new(),
            sched: u64::MAX,
            rng,
            cfg,
            handle,
        }
    }

    pub fn name(&self) -> &str {
        &self.cfg.name
    }
    pub fn version(&self) -> Version {
        self.cfg.version
    }
    pub fn is_online(&self) -> bool {
        self.phase == Phase::Online
    }
    /// `player_loaded` has been sent.
    pub fn spawned(&self) -> bool {
        self.client.client_loaded()
    }

    // ───────────────────────────── connection ─────────────────────────────

    /// Open the socket (non-blocking). The caller registers it with the poller.
    pub(crate) fn connect(&mut self, now: u64) -> std::io::Result<()> {
        let addr = self.cfg.addr.ok_or_else(|| std::io::Error::new(ErrorKind::InvalidInput, "address not resolved"))?;
        let sock = match &self.cfg.connector {
            Some(c) => (c.0)(addr)?,
            None => {
                let sock = mio::net::TcpStream::connect(addr)?;
                // `Connection.connect`: `channel.config().setOption(ChannelOption.TCP_NODELAY, true)`.
                sock.set_nodelay(true)?;
                crate::stream::Stream::Tcp(sock)
            }
        };
        self.sock = Some(sock);
        self.phase = Phase::Connecting;
        self.connect_deadline = now + 30_000_000_000;
        self.stats.connects += 1;
        self.conn_gen = self.conn_gen.wrapping_add(1);
        self.trace = open_trace(&self.cfg.name, self.conn_gen);
        // A new connection is a new `Connection`, listener and (later) level. A transfer keeps
        // the client (cookies, chat history) and resets it in `start_transfer`.
        if self.transfer.is_none() {
            self.client = self.cfg.new_client();
        }
        self.obs = Observer::new(self.cfg.version, self.cfg.track_entities);
        self.inb = Inbound::new();
        self.outb = Outbound::new();
        self.wire_state = State::Login;
        self.wbuf.clear();
        self.wpos = 0;
        self.pending_main.clear();
        if self.pending_main.capacity() > 128 {
            self.pending_main.shrink_to(32);
        }
        self.compile = None;
        self.was_loaded = false;
        self.had_play = false;
        self.loading_screen = true;
        self.ticks = 0;
        self.disconnect_reason = None;
        self.rx_since_frame = false;
        self.pending_reloads.clear();
        self.pending_transfer = None;
        Ok(())
    }

    fn client_ns(&self, t: u64) -> i64 {
        (t + self.clock_off) as i64
    }
    fn client_ms(&self, t: u64) -> i64 {
        ((t + self.clock_off) / 1_000_000) as i64
    }

    /// The TCP connection is up: `ConnectScreen` sends the handshake and login hello. The client
    /// has been running (ticking in its menus) for some unknown time, so its tick timer is at a
    /// random phase.
    fn on_connected(&mut self, cx: &mut Cx) {
        self.phase = Phase::Online;
        self.connect_deadline = u64::MAX;
        self.timer = DeltaTimer::new(20.0, self.client_ms(cx.now));
        self.timer.delta_tick_residual = self.rng.f64() as f32;
        self.last_frame_t = cx.now;
        self.frame_at = cx.now + self.rng.next_u64() % self.frame.period_ns().max(1);
        self.client.set_time_nanos(self.client_ns(cx.now));
        match self.transfer.take() {
            Some((host, port)) => self.client.start_transfer(&host, port),
            None => self.client.start(),
        }
        self.client.set_wall_clock_millis(wall_clock_millis());
        if let Some(keys) = self.cfg.account.as_ref().and_then(|a| a.services_keys_cached()) {
            self.client.chat.set_services_keys(keys);
        }
        self.flush_out();
        self.end_burst();
        cx.events.push((self.id, Event::Connected));
    }

    pub(crate) fn on_io(&mut self, readable: bool, writable: bool, cx: &mut Cx) {
        if self.phase == Phase::Connecting && (writable || readable) {
            let ok = match self.sock.as_ref() {
                Some(s) => match s.take_error() {
                    Ok(None) => s.connected(),
                    _ => false,
                },
                None => false,
            };
            if ok {
                self.on_connected(cx);
            } else if writable {
                let why = self.sock.as_ref().and_then(|s| s.take_error().ok().flatten()).map(|e| e.to_string()).unwrap_or_else(|| "connection failed".into());
                self.close(&format!("connect: {why}"), cx);
                return;
            } else {
                return;
            }
        }
        if self.phase != Phase::Online {
            return;
        }
        if writable {
            self.flush_wbuf();
        }
        if readable {
            self.run_due_frames(cx);
            self.on_readable(cx);
        }
        self.after_activity(cx);
    }

    /// The netty event loop: read, decrypt, frame, dispatch.
    fn on_readable(&mut self, cx: &mut Cx) {
        let v = self.cfg.version;
        let mut budget = READ_BUDGET;
        let mut closed: Option<String> = None;
        'read: loop {
            let n = match self.sock.as_mut() {
                Some(s) => match s.read(cx.rbuf) {
                    Ok(0) => {
                        closed = Some("connection closed by server".into());
                        break;
                    }
                    Ok(n) => n,
                    Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                    Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                    Err(e) => {
                        closed = Some(format!("read: {e}"));
                        break;
                    }
                },
                None => return,
            };
            self.stats.bytes_in += n as u64;
            self.inb.feed(&cx.rbuf[..n]);
            loop {
                let frame = match self.inb.next_frame() {
                    Ok(Some(f)) => f,
                    Ok(None) => break,
                    Err(e) => {
                        closed = Some(format!("bad frame from server: {e}"));
                        break 'read;
                    }
                };
                self.stats.packets_in += 1;
                self.rx_since_frame = true;
                if let Some(t) = &mut self.trace {
                    use std::io::Write;
                    let _ = writeln!(t, "{} in {:?} {} {}", epoch_micros(), self.wire_state, frame.first().copied().unwrap_or(0xff), frame.len());
                }
                let mut netty_now = cx.now;
                let id = frame.first().copied().unwrap_or(0xff) as i32;
                match self.wire_state {
                    State::Play => {
                        match self.obs.on_play_frame(v, frame, &mut self.seen) {
                            Peek::None => {}
                            Peek::ChunkBatchStart => {
                                self.batch_start = cx.now;
                                self.batch_virtual_ns = 0.0;
                            }
                            Peek::Chunk { bytes } => {
                                if self.cfg.chunk_cost == ChunkCost::Modelled {
                                    // TIMING.md, "Chunk batches".
                                    self.batch_virtual_ns += (25_000.0 + 9.0 * bytes as f64) * self.rng.lognormal(1.0, 0.45);
                                }
                            }
                            Peek::ChunkBatchFinished => netty_now = netty_now.max(self.batch_start + self.batch_virtual_ns as u64),
                            p => self.pending_main.push(p),
                        }
                        if CbPlay::StartConfiguration.id(v.idx()) == Some(id) {
                            self.wire_state = State::Configuration;
                        }
                    }
                    State::Configuration => {
                        if CbConfiguration::FinishConfiguration.id(v.idx()) == Some(id) {
                            self.wire_state = State::Play;
                        }
                    }
                    State::Login => {
                        if CbLogin::LoginFinished.id(v.idx()) == Some(id) {
                            self.wire_state = State::Configuration;
                        }
                    }
                    _ => {}
                }
                self.client.set_time_nanos((netty_now + self.clock_off) as i64);
                self.client.on_frame_received(frame);
                // (the borrow of `frame` ends here)
                if self.client.pending_out() > 0 {
                    self.flush_out();
                }
                if !self.client.net_events.is_empty() {
                    if let Some(why) = self.handle_net_events() {
                        closed = Some(why);
                    }
                }
                if closed.is_some() || self.pending_transfer.is_some() {
                    break 'read;
                }
            }
            budget = budget.saturating_sub(n);
            if budget == 0 {
                // Let the other bots run; the level-triggered re-arm below gets us called again.
                self.handle.kick(self.id);
                break;
            }
        }
        self.end_burst();
        // Keep ordinary buffers, give back what one huge packet (registries, a big chunk) grew.
        self.inb.trim(32 << 10);
        self.drain_seen(cx);
        if let Some(why) = closed {
            self.close(&why, cx);
        }
    }

    fn drain_seen(&mut self, cx: &mut Cx) {
        if self.seen.is_empty() {
            return;
        }
        for s in self.seen.drain(..) {
            let ev = match s {
                Seen::Chat(l) => Event::Chat(l),
                Seen::Health { health, food } => Event::Health { health, food },
                Seen::Death { message } => Event::Death { message },
                Seen::EntityAdded(id) => Event::EntityAdded(id),
                Seen::EntityRemoved(id) => Event::EntityRemoved(id),
                Seen::Screen(s) => Event::Screen(s),
            };
            if cx.wanted & ev.bit() != 0 {
                cx.events.push((self.id, ev));
            }
        }
        if self.seen.capacity() > 128 {
            self.seen.shrink_to(32);
        }
    }

    // ───────────────────────────── writing ─────────────────────────────

    /// Put everything the client queued on the wire, in order.
    fn flush_out(&mut self) {
        while let Some(f) = self.client.pop_out() {
            self.stats.packets_out += 1;
            if let Some(t) = &mut self.trace {
                use std::io::Write;
                let hex: String = f.iter().map(|b| format!("{b:02x}")).collect();
                let _ = writeln!(t, "{} out {:?} {}", epoch_micros(), self.client.state(), hex);
            }
            match self.cfg.flush {
                FlushMode::PerPacket => {
                    let mut s = std::mem::take(&mut self.scratch);
                    s.clear();
                    self.outb.write(&f, &mut s);
                    self.write_now(&s);
                    self.scratch = s;
                }
                FlushMode::PerBurst => self.outb.write(&f, &mut self.wbuf),
            }
        }
    }

    /// End of a burst of sends: in `PerBurst` mode this is the one `write`.
    fn end_burst(&mut self) {
        if let Some(t) = &mut self.trace {
            use std::io::Write;
            let _ = t.flush();
        }
        if self.cfg.flush == FlushMode::PerBurst && self.wpos < self.wbuf.len() {
            self.flush_wbuf();
        }
    }

    fn write_now(&mut self, data: &[u8]) {
        if self.wpos < self.wbuf.len() {
            // Earlier bytes are still waiting for the socket: keep order.
            self.wbuf.extend_from_slice(data);
            return;
        }
        let Some(s) = self.sock.as_mut() else { return };
        self.stats.writes += 1;
        match s.write(data) {
            Ok(n) => {
                self.stats.bytes_out += n as u64;
                if n < data.len() {
                    self.wbuf.clear();
                    self.wpos = 0;
                    self.wbuf.extend_from_slice(&data[n..]);
                }
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock || e.kind() == ErrorKind::Interrupted => {
                self.wbuf.clear();
                self.wpos = 0;
                self.wbuf.extend_from_slice(data);
            }
            Err(e) => self.disconnect_reason = Some(format!("write: {e}")),
        }
    }

    /// Write what is buffered; the socket tells us (edge-triggered) when it has room again.
    fn flush_wbuf(&mut self) {
        let Some(s) = self.sock.as_mut() else { return };
        while self.wpos < self.wbuf.len() {
            self.stats.writes += 1;
            match s.write(&self.wbuf[self.wpos..]) {
                Ok(0) => break,
                Ok(n) => {
                    self.wpos += n;
                    self.stats.bytes_out += n as u64;
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => {
                    self.disconnect_reason = Some(format!("write: {e}"));
                    break;
                }
            }
        }
        if self.wpos == self.wbuf.len() {
            self.wbuf.clear();
            self.wpos = 0;
            if self.wbuf.capacity() > (32 << 10) {
                self.wbuf.shrink_to(8 << 10);
            }
        } else if self.wbuf.len() - self.wpos > MAX_WBUF {
            self.disconnect_reason = Some("server stopped reading (outbound buffer full)".into());
        }
    }

    // ───────────────────────────── frames ─────────────────────────────

    #[inline]
    fn target_mspt(&self) -> f32 {
        // `Minecraft.getTickTargetMillis`: the client's `TickRateManager` (entities::tickrate)
        // while there is a level, else the default.
        let default = self.timer.ms_per_tick();
        if self.client.play.is_some() {
            self.client.entities.tick_rate.tick_target_millis(default)
        } else {
            default
        }
    }

    /// Would the next frame do anything a server (or a caller) could notice, apart from ticks?
    #[inline]
    fn has_frame_work(&self) -> bool {
        self.rx_since_frame || !self.inputs.is_empty() || !self.pending_reloads.is_empty() || self.pending_pack_answer.is_some() || self.every_frame_matters() || self.mouse_plan.is_some() || self.mouse_acc != (0.0, 0.0) || self.compile.is_some() || self.actions.wants_frames()
    }

    /// Frames that do nothing else still matter while riding (each frame's `turnPlayer(0, 0)`
    /// re-clamps a passenger's yaw) or with a screen open (hover and drag run per frame): then
    /// every frame is run.
    #[inline]
    fn every_frame_matters(&self) -> bool {
        self.client.play.is_some() && (self.client.entities.player_vehicle().is_some() || !matches!(self.client.inventory.screen, golem_client::inventory::screens::Screen::None))
    }

    /// When the shard has to look at this bot again.
    pub(crate) fn next_wake(&self) -> u64 {
        let mut t = match self.phase {
            Phase::Idle => self.connect_at,
            Phase::Connecting => self.connect_deadline,
            Phase::Closed => u64::MAX,
            Phase::Online => {
                let mut t = self.frame_at;
                if !self.has_frame_work() {
                    let ms = self.timer.earliest_tick_ms(self.target_mspt());
                    let ns = (ms as u64).saturating_mul(1_000_000).saturating_sub(self.clock_off);
                    t = t.max(ns);
                }
                t
            }
        };
        for w in &self.waiters {
            t = t.min(w.deadline);
        }
        t
    }

    /// Run every frame whose start time has come.
    pub(crate) fn on_timer(&mut self, cx: &mut Cx) {
        match self.phase {
            Phase::Connecting => {
                if cx.now >= self.connect_deadline {
                    self.close("connect: timed out", cx);
                }
                return;
            }
            Phase::Online => {}
            _ => {
                self.check_waiters(cx.now);
                return;
            }
        }
        self.run_due_frames(cx);
        self.after_activity(cx);
    }

    /// Run (or skip, when nothing can happen in them) all frames that have started by now.
    /// Called before anything new is given to the bot, so that a packet or input arriving now is
    /// seen by the first frame that starts after it, not by one that should already have run.
    pub(crate) fn run_due_frames(&mut self, cx: &mut Cx) {
        while self.frame_at <= cx.now && self.phase == Phase::Online {
            let mut t = self.frame_at;
            let work = self.has_frame_work() || self.timer.peek(self.client_ms(t), self.target_mspt()) > 0;
            if work {
                let late = cx.now - t;
                if late > LATE_NS {
                    self.stats.late_frames += 1;
                    self.stats.max_late_ns = self.stats.max_late_ns.max(late);
                    t = cx.now;
                }
                self.frame(t, cx);
            } else {
                let mspt = self.target_mspt();
                self.timer.advance_game_time(self.client_ms(t), mspt);
                self.stats.frames_skipped += 1;
            }
            self.last_frame_t = t;
            self.frame_at = self.frame.next_frame(t, &mut self.rng);
        }
    }

    /// One pass of `Minecraft.runTick(true)` at time `t`.
    fn frame(&mut self, t: u64, cx: &mut Cx) {
        self.stats.frames_run += 1;
        self.rx_since_frame = false;
        self.client.set_time_nanos(self.client_ns(t));

        // Input events the window system delivered since the previous frame (vanilla polls them
        // at the end of a frame, so they are in effect before this frame's ticks).
        if self.actions.is_active() {
            let mut r = std::mem::take(&mut self.actions);
            r.step(self, cx);
            self.actions = r;
        }
        while let Some(ev) = self.inputs.pop_front() {
            self.client.input(&ev);
        }
        if let Some(accept) = self.pending_pack_answer.take() {
            self.client.answer_pack_prompt(accept);
        }
        // A headless client has nothing to reload: the reload "finishes" in the next frame.
        for r in std::mem::take(&mut self.pending_reloads) {
            self.client.resource_packs_reloaded(r, true);
        }
        if self.client.pending_out() > 0 {
            self.flush_out();
        }

        // `int ticksToDo = this.deltaTracker.advanceGameTime(Util.getMillis())` comes first.
        let mspt = self.target_mspt();
        let ticks_to_do = self.timer.advance_game_time(self.client_ms(t), mspt);

        // `packetProcessor.processQueuedPackets()`
        self.client.run_frame();
        // (ticking_state / ticking_step reach the client's TickRateManager through run_frame.)
        self.pending_main.clear();
        if self.pending_main.capacity() > 128 {
            self.pending_main.shrink_to(32);
        }
        self.take_net_events();
        if self.client.pending_out() > 0 {
            self.flush_out();
        }
        let has_play = self.client.play.is_some();
        if has_play && !self.had_play {
            cx.events.push((self.id, Event::Joined));
        }
        self.had_play = has_play;
        self.sync_loading_screen();

        // `for (int i = 0; i < Math.min(10, ticksToDo); i++) this.tick();`
        if ticks_to_do > 10 {
            self.stats.dropped_ticks += (ticks_to_do - 10) as u64;
        }
        for _ in 0..ticks_to_do.min(10) {
            let in_world = self.client.state() == State::Play && self.client.play.is_some();
            self.client.tick();
            self.sync_loading_screen();
            if in_world {
                self.ticks += 1;
                if cx.wanted & EV_TICK != 0 {
                    cx.events.push((self.id, Event::Tick(self.ticks)));
                }
            }
            if self.client.pending_out() > 0 {
                self.flush_out();
            }
        }

        // `ClientPacketListener.tick`: `if (chatSession != null && keyPairManager.shouldRefreshKeyPair()) prepareKeyPair()`.
        // Checked once per frame rather than per tick: the manager's interval is an hour.
        if ticks_to_do > 0 {
            if let Some(acc) = &self.cfg.account {
                if self.client.chat.has_chat_session() && acc.should_refresh_key_pair(golem_auth::Instant::from_millis(wall_clock_millis())) {
                    self.client.prepare_key_pair();
                    self.take_net_events();
                }
            }
        }

        // `mouseHandler.handleAccumulatedMovement()`: one turn per frame.
        if let Some(plan) = &mut self.mouse_plan {
            let (dx, dy) = plan.step(t.saturating_sub(self.last_frame_t));
            self.mouse_acc.0 += dx as f64;
            self.mouse_acc.1 += dy as f64;
            if plan.is_done() {
                self.mouse_plan = None;
            }
        }
        if self.mouse_acc != (0.0, 0.0) {
            let (dx, dy) = std::mem::take(&mut self.mouse_acc);
            self.client.input(&InputEvent::Turn { dx, dy, smooth_camera: false, scoping: false });
        }
        // End of the rendered frame: `turnPlayer(0, 0)` when the mouse did not move (re-rounds a
        // passenger's clamped yaw), a screen's per-frame hover and drag handling.
        if self.client.play.is_some() {
            self.client.input(&InputEvent::Frame);
        }

        // "Render": the section the player stands in gets compiled a few frames after its chunk
        // has been handled (TIMING.md, "player_loaded").
        self.model_section_compile(t);

        let loaded = self.client.client_loaded();
        if loaded && !self.was_loaded {
            cx.events.push((self.id, Event::Spawned));
        }
        self.was_loaded = loaded;
        if self.client.pending_out() > 0 {
            self.flush_out();
        }
        self.end_burst();
    }

    /// The one screen the driver owns: `LevelLoadingScreen`. Vanilla shows it from the login (or
    /// respawn) packet until the tick in which the level is ready, the same tick `player_loaded`
    /// is sent (`LevelLoadingScreen.tick` -> `onClose`). While it is up, key presses do not
    /// reach the key mappings; closing it grabs the mouse. The client learns about screens through
    /// `InputEvent::Screen`, exactly as a tape replay tells it.
    fn sync_loading_screen(&mut self) {
        if self.client.play.is_none() {
            return;
        }
        let want = !self.client.client_loaded();
        if want != self.loading_screen {
            self.loading_screen = want;
            let class = if want { "net.minecraft.client.gui.screens.LevelLoadingScreen" } else { "" };
            self.client.input(&InputEvent::Screen { class: class.to_owned(), container: -1, title: String::new() });
        }
    }

    /// The render thread's `getPlayerCompiledSectionCallback`: once the client waits for the
    /// player's section (`game_event` 13) and has the player's chunk, the section counts as
    /// compiled after a real-time delay (`SectionCompile`), reported in the first frame after it.
    fn model_section_compile(&mut self, t: u64) {
        let Some(pl) = &self.client.play else {
            self.compile = None;
            return;
        };
        let bp = pl.player.block_position();
        if self.client.client_loaded() || !self.client.waiting_for_player_section() || !pl.level.has_chunk(bp.x >> 4, bp.z >> 4) {
            self.compile = None;
            return;
        }
        let (mode, rng) = (self.cfg.section_compile, &mut self.compile_rng);
        let due = *self.compile.get_or_insert_with(|| t + (mode.sample_ms(rng) * 1e6) as u64);
        if t >= due {
            self.client.player_section_compiled();
        }
    }

    fn take_net_events(&mut self) {
        if self.client.net_events.is_empty() {
            return;
        }
        if self.client.pending_out() > 0 {
            self.flush_out();
        }
        if let Some(why) = self.handle_net_events() {
            self.disconnect_reason = Some(why);
        }
    }

    /// Act on the client's requests, in order. Every frame queued before them has been written
    /// (the key packet must leave in plaintext). Returns a reason to disconnect.
    fn handle_net_events(&mut self) -> Option<String> {
        let mut closed = None;
        // Answering a request can raise new ones (the session join answer queues the key
        // packet and `EnableEncryption`).
        while !self.client.net_events.is_empty() {
            for ev in std::mem::take(&mut self.client.net_events) {
                match ev {
                    NetEvent::SetCompression(t) => {
                        self.inb.set_threshold(t);
                        self.outb.set_threshold(t);
                    }
                    NetEvent::Disconnected(why) => {
                        closed.get_or_insert(why);
                    }
                    NetEvent::EnableEncryption { secret } => {
                        self.inb.set_key(&secret);
                        self.outb.set_key(&secret);
                    }
                    NetEvent::JoinSession { server_hash } => match self.cfg.account.clone() {
                        Some(acc) => self.request(move || acc.join(&server_hash), |b, r| b.client.session_joined(r)),
                        None => self.client.session_joined(Err(crate::requests::no_account_join_error())),
                    },
                    NetEvent::PrepareKeyPair => match self.cfg.account.clone() {
                        Some(acc) => self.request(
                            move || {
                                let keys = acc.services_keys();
                                (keys, acc.key_pair(golem_auth::Instant::from_millis(wall_clock_millis())))
                            },
                            |b, (keys, pair)| {
                                b.client.chat.set_services_keys(keys);
                                b.client.chat.key_pair_ready(pair);
                            },
                        ),
                        // `ProfileKeyPairManager.EMPTY_KEY_MANAGER`: completes at once, empty.
                        None => self.client.chat.key_pair_ready(None),
                    },
                    NetEvent::DownloadResourcePacks { request, packs } => {
                        let (v, name, uuid) = (self.cfg.version, self.cfg.name.clone(), self.client.cfg.uuid);
                        self.request(move || crate::requests::download_packs(v, &name, uuid, &packs), move |b, failed| b.client.resource_packs_downloaded(request, &failed));
                    }
                    NetEvent::ReloadResourcePacks { request, .. } => self.pending_reloads.push(request),
                    NetEvent::Transfer { host, port } => self.pending_transfer = Some((host, port)),
                }
            }
            if self.client.pending_out() > 0 {
                self.flush_out();
            }
        }
        closed
    }

    /// Run `work` on the worker pool; `done` gets its result on this bot's shard thread, unless
    /// the connection that asked is gone by then. Whatever `done` makes the client send leaves at
    /// once.
    fn request<R: Send + 'static>(&self, work: impl FnOnce() -> R + Send + 'static, done: impl FnOnce(&mut BotCore, R) + Send + 'static) {
        let gen = self.conn_gen;
        self.handle.blocking(self.id, work, move |b, cx, r| {
            if b.conn_gen != gen || b.phase != Phase::Online {
                return;
            }
            b.run_due_frames(cx);
            done(b, r);
            if b.client.pending_out() > 0 {
                b.flush_out();
            }
            b.take_net_events();
            b.end_burst();
            b.after_activity(cx);
        });
    }

    /// `ClientboundTransferPacket`: drop this connection and connect to the new address with the
    /// same client (`ConnectScreen.startConnecting` with a `TransferState`).
    fn begin_transfer(&mut self, host: String, port: u16, cx: &mut Cx) {
        self.end_burst();
        self.sock = None;
        self.frame_at = u64::MAX;
        self.inputs.clear();
        self.mouse_plan = None;
        self.mouse_acc = (0.0, 0.0);
        self.compile = None;
        let mut r = std::mem::take(&mut self.actions);
        r.abort(self, cx, "transferred");
        self.actions = r;
        self.phase = Phase::Idle;
        self.connect_at = u64::MAX;
        self.transfer = Some((host.clone(), port));
        self.emit(cx, Event::Transferring { host: host.clone(), port });
        let gen = self.conn_gen;
        let resolver = self.cfg.resolver.clone().unwrap_or_default();
        self.handle.blocking(
            self.id,
            // handleTransfer: new ServerAddress(host, port) through ConnectScreen's resolver.
            move || resolver.resolve(&crate::resolve::ServerAddress::new(&host, port)),
            move |b, cx, addr| {
                if b.conn_gen != gen || b.transfer.is_none() {
                    return;
                }
                match addr {
                    Some(r) => {
                        b.cfg.addr = Some(r.addr);
                        if let Some(t) = &mut b.transfer {
                            *t = (r.host_name, r.port);
                        }
                        b.connect_at = cx.now;
                    }
                    None => {
                        b.transfer = None;
                        b.phase = Phase::Connecting;
                        b.close("transfer: cannot resolve the address", cx);
                    }
                }
            },
        );
    }

    /// Not coming back: closed, or waiting to reconnect after a disconnect (not a transfer).
    fn gone(&self) -> bool {
        self.phase == Phase::Closed || (self.phase == Phase::Idle && self.stats.connects > 0 && self.transfer.is_none())
    }

    /// Bookkeeping after anything happened: errors, waiters.
    fn after_activity(&mut self, cx: &mut Cx) {
        if self.phase == Phase::Online {
            if let Some(why) = self.disconnect_reason.take() {
                self.close(&why, cx);
                return;
            }
            if let Some((host, port)) = self.pending_transfer.take() {
                self.begin_transfer(host, port, cx);
                return;
            }
        }
        self.check_waiters(cx.now);
    }

    pub(crate) fn check_waiters(&mut self, now: u64) {
        if self.waiters.is_empty() {
            return;
        }
        let mut i = 0;
        while i < self.waiters.len() {
            let res = if self.cond_met(&self.waiters[i].cond) {
                Some(WaitResult::Met)
            } else if self.gone() {
                Some(WaitResult::Gone(self.disconnect_reason.clone().unwrap_or_else(|| "disconnected".into())))
            } else if now >= self.waiters[i].deadline {
                Some(WaitResult::TimedOut)
            } else {
                None
            };
            match res {
                Some(r) => {
                    let w = self.waiters.swap_remove(i);
                    (w.done)(r, self);
                }
                None => i += 1,
            }
        }
    }

    pub fn cond_met(&self, c: &Condition) -> bool {
        match c {
            Condition::Spawned => self.spawned(),
            Condition::OnGround => self.client.play.as_ref().map(|p| p.player.on_ground()).unwrap_or(false),
            Condition::Tick(n) => self.ticks >= *n,
            Condition::ChatContains { text, after } => self.obs.chat.iter().any(|l| l.seq >= *after && l.text.contains(text.as_str())),
            Condition::ActionDone(id) => self.actions.is_finished(*id),
            Condition::Idle => !self.actions.is_active() && self.mouse_plan.is_none() && self.inputs.is_empty(),
            Condition::Disconnected => self.gone(),
            Condition::Near { x, z, radius } => self
                .client
                .play
                .as_ref()
                .map(|p| {
                    let (dx, dz) = (p.player.get_x() - x, p.player.get_z() - z);
                    dx * dx + dz * dz <= radius * radius
                })
                .unwrap_or(false),
            Condition::Custom(f) => f(self),
        }
    }

    /// Wait for a condition; `done` runs on the shard thread.
    pub fn wait(&mut self, cond: Condition, timeout_ns: u64, now: u64, done: Box<dyn FnOnce(WaitResult, &BotCore) + Send>) {
        if self.cond_met(&cond) {
            return done(WaitResult::Met, self);
        }
        if matches!(cond, Condition::Disconnected) {
            // handled by cond_met
        } else if self.phase == Phase::Closed {
            return done(WaitResult::Gone(self.disconnect_reason.clone().unwrap_or_else(|| "disconnected".into())), self);
        }
        self.waiters.push(Waiter { cond, deadline: now.saturating_add(timeout_ns), done });
    }

    /// Close the connection (ours or the server's doing) and tell everyone.
    pub(crate) fn close(&mut self, why: &str, cx: &mut Cx) {
        if matches!(self.phase, Phase::Closed | Phase::Idle) {
            return;
        }
        self.end_burst();
        // Dropping the stream closes it; the shard deregisters by dropping too (epoll removes
        // closed descriptors).
        self.sock = None;
        self.frame_at = u64::MAX;
        self.inputs.clear();
        self.mouse_plan = None;
        self.mouse_acc = (0.0, 0.0);
        self.compile = None;
        let mut r = std::mem::take(&mut self.actions);
        r.abort(self, cx, "disconnected");
        self.actions = r;
        self.disconnect_reason = Some(why.to_owned());
        cx.events.push((self.id, Event::Disconnected { reason: why.to_owned() }));
        match self.cfg.reconnect_after_ms {
            Some(ms) => {
                self.phase = Phase::Idle;
                self.connect_at = cx.now + ms * 1_000_000;
            }
            None => self.phase = Phase::Closed,
        }
        self.check_waiters(cx.now);
    }

    // ───────────────────────────── control surface ─────────────────────────────

    /// Queue an input event; it reaches the client at the start of the next frame, as an event
    /// from the window system would.
    pub fn input(&mut self, ev: InputEvent) {
        if self.phase == Phase::Online {
            self.inputs.push_back(ev);
        }
    }
    /// Raw mouse movement in counts, added to what the next frame's turn consumes.
    pub fn mouse_move(&mut self, dx: f64, dy: f64) {
        if self.phase == Phase::Online {
            self.mouse_acc.0 += dx;
            self.mouse_acc.1 += dy;
        }
    }
    /// Start a planned hand movement (replaces one in progress).
    pub fn mouse_plan(&mut self, plan: MousePlan) {
        if self.phase == Phase::Online && !plan.is_done() {
            self.mouse_plan = Some(plan);
        }
    }
    /// Is the server resource pack prompt open (only with `ServerPackStatus::Ask`)?
    pub fn pack_prompt_open(&self) -> bool {
        self.client.pack_prompt_open()
    }
    /// Click "Yes" or "No" on the resource pack prompt; takes effect in the next frame.
    pub fn answer_pack_prompt(&mut self, accept: bool) {
        if self.phase == Phase::Online {
            self.pending_pack_answer = Some(accept);
        }
    }
    /// Press or release a key mapping (`key.forward`, `key.jump`, ...) through a key event.
    pub fn key(&mut self, mapping: &str, down: bool) {
        self.input(crate::keys::key_event(self.cfg.version, mapping, down));
    }
    pub(crate) fn emit(&self, cx: &mut Cx, ev: Event) {
        if cx.wanted & ev.bit() != 0 {
            cx.events.push((self.id, ev));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn section_compile_delays_are_reproducible_floored_and_centred() {
        let m = SectionCompile::default();
        let draw = |seed| {
            let mut r = Rng::new(seed);
            (0..2000).map(|_| m.sample_ms(&mut r)).collect::<Vec<_>>()
        };
        let a = draw(7);
        assert_eq!(a, draw(7), "same seed, same delays");
        assert_ne!(a, draw(8));
        assert!(a.iter().all(|&x| x >= SectionCompile::MEASURED_FLOOR_MS as f64));
        let mut s = a.clone();
        s.sort_by(f64::total_cmp);
        let median = s[s.len() / 2];
        assert!((500.0..750.0).contains(&median), "median {median}");
        let mut r = Rng::new(1);
        assert_eq!(SectionCompile::Fixed { ms: 250 }.sample_ms(&mut r), 250.0);
        assert_eq!(SectionCompile::Immediate.sample_ms(&mut r), 0.0);
        let high = SectionCompile::Measured { floor_ms: 5000 };
        assert!((0..100).all(|_| high.sample_ms(&mut r) >= 5000.0));
    }
}
