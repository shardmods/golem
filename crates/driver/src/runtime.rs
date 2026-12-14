//! The runtime: shard threads, bot placement, join throttling, and the `Bot` handle programs use.

use crate::actions::Action;
use crate::blocking::Pool;
use crate::bot::{BotConfig, BotCore, BotId, Condition, Event, WaitResult};
use crate::observe::{ChatLine, EntityInfo, Screen, Slot};
use crate::query::{BlockInfo, PlayerState, RayHit};
use crate::shard::{Cmd, Shard, ShardHandle, ShardStats};
use golem_client::input::InputEvent;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct RuntimeConfig {
    /// Shard threads; 0 = one per available core.
    pub shards: usize,
    /// At most this many new connections per second over the whole runtime (0 = no limit).
    pub joins_per_second: f64,
    /// Threads for blocking work.
    pub blocking_threads: usize,
    /// Pin shard `i` to CPU `i` (Linux).
    pub pin: bool,
    /// DNS servers for SRV lookups (`None`: /etc/resolv.conf, as vanilla's JNDI resolver).
    pub dns_servers: Option<Vec<std::net::SocketAddr>>,
    /// Fetch Mojang's server blocklist on the first connect, as vanilla does (see resolve.rs).
    pub blocklist: bool,
}

impl Default for RuntimeConfig {
    fn default() -> Self {
        RuntimeConfig { shards: 0, joins_per_second: 0.0, blocking_threads: 2, pin: false, dns_servers: None, blocklist: true }
    }
}

/// Events buffered per subscription before new ones are dropped.
pub const SUB_QUEUE: usize = 1 << 16;

pub struct Runtime {
    shards: Vec<ShardHandle>,
    threads: Mutex<Vec<std::thread::JoinHandle<()>>>,
    next_id: AtomicU64,
    names: Mutex<HashMap<String, BotId>>,
    epoch: Instant,
    /// Next free connect slot (ns since epoch) for the join throttle.
    next_join: Mutex<u64>,
    join_interval_ns: AtomicU64,
    pub pool: Arc<Pool>,
    pub resolver: Arc<crate::resolve::Resolver>,
}

#[derive(Debug)]
pub enum Error {
    /// The bot (or the runtime) no longer exists.
    Gone,
    Timeout,
    Resolve(String),
    Other(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Gone => write!(f, "bot is gone"),
            Error::Timeout => write!(f, "timed out"),
            Error::Resolve(s) => write!(f, "cannot resolve {s}"),
            Error::Other(s) => write!(f, "{s}"),
        }
    }
}
impl std::error::Error for Error {}

impl Runtime {
    pub fn new(cfg: RuntimeConfig) -> std::io::Result<Arc<Runtime>> {
        let n = if cfg.shards == 0 { std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) } else { cfg.shards };
        let epoch = Instant::now();
        let pool = Pool::new(cfg.blocking_threads);
        let mut shards = Vec::new();
        let mut threads = Vec::new();
        for i in 0..n {
            let (seed, handle) = Shard::prepare(i, n, pool.clone())?;
            shards.push(handle);
            let pin = cfg.pin;
            threads.push(std::thread::Builder::new().name(format!("golem-shard-{i}")).spawn(move || {
                if pin {
                    // SAFETY: plain syscalls on a local, zero-initialised set.
                    unsafe {
                        let mut set: libc::cpu_set_t = std::mem::zeroed();
                        libc::CPU_SET(i % libc::CPU_SETSIZE as usize, &mut set);
                        libc::sched_setaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &set);
                    }
                }
                Shard::start(seed, epoch)
            })?);
        }
        let interval = if cfg.joins_per_second > 0.0 { (1e9 / cfg.joins_per_second) as u64 } else { 0 };
        Ok(Arc::new(Runtime {
            shards,
            threads: Mutex::new(threads),
            next_id: AtomicU64::new(0),
            names: Mutex::new(HashMap::new()),
            epoch,
            next_join: Mutex::new(0),
            join_interval_ns: AtomicU64::new(interval),
            pool,
            resolver: Arc::new(crate::resolve::Resolver::new(cfg.dns_servers.clone(), cfg.blocklist)),
        }))
    }

    pub fn shard_count(&self) -> usize {
        self.shards.len()
    }
    /// Nanoseconds since the runtime started (the clock bots are scheduled on).
    pub fn now(&self) -> u64 {
        self.epoch.elapsed().as_nanos() as u64
    }
    pub fn set_joins_per_second(&self, rate: f64) {
        self.join_interval_ns.store(if rate > 0.0 { (1e9 / rate) as u64 } else { 0 }, Ordering::Relaxed);
    }

    fn handle_of(&self, id: BotId) -> &ShardHandle {
        &self.shards[(id % self.shards.len() as u64) as usize]
    }

    /// Create a bot and connect it (when the join throttle allows). Names must be unique among
    /// live bots.
    pub fn spawn(&self, mut cfg: BotConfig) -> Result<Bot, Error> {
        if cfg.resolver.is_none() {
            cfg.resolver = Some(self.resolver.clone());
        }
        if cfg.addr.is_none() {
            // ConnectScreen.connect: ServerNameResolver (SRV redirect, blocklist), then the
            // handshake carries the resolved address's host name and port.
            let a = crate::resolve::ServerAddress::new(&cfg.host, cfg.port);
            let r = self.resolver.resolve(&a).ok_or_else(|| Error::Resolve(format!("{}:{}: unknown host", cfg.host, cfg.port)))?;
            cfg.addr = Some(r.addr);
            cfg.handshake_host.get_or_insert(r.host_name);
            cfg.handshake_port.get_or_insert(r.port);
        }
        if cfg.handshake_host.is_none() {
            cfg.handshake_host = Some(crate::requests::vanilla_handshake_host(&cfg.host, cfg.addr.unwrap().ip()));
        }
        let id = {
            let mut names = self.names.lock().unwrap();
            if names.contains_key(&cfg.name) {
                return Err(Error::Other(format!("a bot named {} already exists", cfg.name)));
            }
            let id = self.next_id.fetch_add(1, Ordering::Relaxed);
            names.insert(cfg.name.clone(), id);
            id
        };
        let connect_at = {
            let now = self.now();
            let interval = self.join_interval_ns.load(Ordering::Relaxed);
            let mut next = self.next_join.lock().unwrap();
            let at = (*next).max(now);
            *next = at + interval;
            at
        };
        let h = self.handle_of(id).clone();
        let h2 = h.clone();
        if !h.run(move |sh| sh.add(BotCore::new(id, cfg, connect_at, h2))) {
            return Err(Error::Gone);
        }
        Ok(Bot { id, shard: h })
    }

    pub fn bot(&self, name: &str) -> Option<Bot> {
        let id = *self.names.lock().unwrap().get(name)?;
        Some(Bot { id, shard: self.handle_of(id).clone() })
    }
    pub fn bot_by_id(&self, id: BotId) -> Bot {
        Bot { id, shard: self.handle_of(id).clone() }
    }
    /// (name, handle) of every bot, in creation order.
    pub fn bots(&self) -> Vec<(String, Bot)> {
        let names = self.names.lock().unwrap();
        let mut v: Vec<(String, Bot)> = names.iter().map(|(n, id)| (n.clone(), Bot { id: *id, shard: self.handle_of(*id).clone() })).collect();
        v.sort_by_key(|b| b.1.id);
        v
    }
    pub fn name_of(&self, id: BotId) -> Option<String> {
        self.names.lock().unwrap().iter().find(|(_, i)| **i == id).map(|(n, _)| n.clone())
    }

    /// Disconnect a bot and free its name.
    pub fn remove(&self, bot: &Bot) {
        self.names.lock().unwrap().retain(|_, id| *id != bot.id);
        let id = bot.id;
        bot.shard.run(move |sh| sh.remove(id));
    }

    /// Receive events (see the `EV_*` masks) from every bot.
    pub fn subscribe(&self, mask: u32) -> Receiver<(BotId, Event)> {
        let (tx, rx) = sync_channel(SUB_QUEUE);
        for h in &self.shards {
            let tx = tx.clone();
            h.run(move |sh| sh.subscribe(mask, tx));
        }
        rx
    }

    /// Per-shard totals.
    pub fn shard_stats(&self) -> Vec<ShardStats> {
        let (tx, rx) = std::sync::mpsc::channel();
        for h in &self.shards {
            let tx = tx.clone();
            let i = h.index;
            h.run(move |sh| {
                let _ = tx.send((i, sh.stats()));
            });
        }
        drop(tx);
        let mut v = vec![ShardStats::default(); self.shards.len()];
        while let Ok((i, s)) = rx.recv_timeout(Duration::from_secs(10)) {
            v[i] = s;
        }
        v
    }
    pub fn stats(&self) -> ShardStats {
        let mut t = ShardStats::default();
        for s in self.shard_stats() {
            t.add(&s);
        }
        t
    }

    /// Disconnect everything and stop the shard threads.
    pub fn shutdown(&self) {
        for h in &self.shards {
            h.send(Cmd::Stop);
        }
        for t in self.threads.lock().unwrap().drain(..) {
            let _ = t.join();
        }
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// A handle to one bot. Cheap to clone; every method hops to the bot's shard thread.
#[derive(Clone)]
pub struct Bot {
    pub id: BotId,
    shard: ShardHandle,
}

const CALL_TIMEOUT: Duration = Duration::from_secs(30);

impl Bot {
    /// Run a closure on the bot's shard thread without waiting for it.
    pub fn post(&self, f: impl FnOnce(&mut BotCore) + Send + 'static) {
        let id = self.id;
        self.shard.run(move |sh| {
            sh.catch_up(id);
            if let Some(b) = sh.bot_mut(id) {
                f(b);
            }
            sh.touch(id);
        });
    }

    /// Run a closure on the bot's shard thread whether or not the bot still exists there
    /// (`None` when it does not), with the shard clock. Returns false if the runtime is gone.
    pub fn try_post(&self, f: impl FnOnce(Option<&mut BotCore>, u64) + Send + 'static) -> bool {
        let id = self.id;
        self.shard.run(move |sh| {
            sh.catch_up(id);
            let now = sh.now();
            f(sh.bot_mut(id), now);
            sh.touch(id);
        })
    }

    /// Run a closure on the bot's shard thread and return what it returns. This is the general
    /// form: everything a `BotCore` exposes (the `Client`, its level, the simulated player) is
    /// reachable from here.
    pub fn with<R: Send + 'static>(&self, f: impl FnOnce(&mut BotCore) -> R + Send + 'static) -> Result<R, Error> {
        let (tx, rx) = std::sync::mpsc::channel();
        let id = self.id;
        let sent = self.shard.run(move |sh| {
            sh.catch_up(id);
            if let Some(b) = sh.bot_mut(id) {
                let _ = tx.send(f(b));
            }
            sh.touch(id);
        });
        if !sent {
            return Err(Error::Gone);
        }
        match rx.recv_timeout(CALL_TIMEOUT) {
            Ok(r) => Ok(r),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Err(Error::Timeout),
            Err(_) => Err(Error::Gone),
        }
    }

    // ── inputs ──

    /// Send one input event, exactly as the window system would deliver it.
    pub fn input(&self, ev: InputEvent) {
        self.post(move |b| b.input(ev));
    }
    /// Press (`down`) or release a key mapping such as `key.forward`.
    pub fn key(&self, mapping: &str, down: bool) {
        let m = mapping.to_owned();
        self.post(move |b| b.key(&m, down));
    }
    /// Raw mouse movement in counts (positive x turns right, positive y looks down).
    pub fn mouse_move(&self, dx: f64, dy: f64) {
        self.post(move |b| b.mouse_move(dx, dy));
    }
    pub fn chat(&self, text: &str) {
        self.input(InputEvent::Chat(text.to_owned()));
    }
    /// A command, without the leading slash.
    pub fn command(&self, text: &str) {
        self.input(InputEvent::Command(text.to_owned()));
    }

    // ── actions ──

    /// Queue an action; returns its id.
    pub fn act(&self, a: Action) -> Result<u64, Error> {
        self.with(move |b| b.actions.push(a))
    }
    /// Queue an action and wait until it has finished. `Ok(Err(detail))` is an action that
    /// failed (e.g. `WalkTo` got stuck).
    pub fn run(&self, a: Action, timeout: Duration) -> Result<Result<(), String>, Error> {
        let id = self.act(a)?;
        match self.wait(Condition::ActionDone(id), timeout)? {
            WaitResult::Met => self.with(move |b| match b.actions.outcome(id) {
                Some((true, _)) => Ok(()),
                Some((false, why)) => Err(why.to_owned()),
                None => Err("outcome forgotten".to_owned()),
            }),
            WaitResult::TimedOut => Err(Error::Timeout),
            WaitResult::Gone(why) => Ok(Err(why)),
        }
    }
    /// Stop all actions, releasing the keys they hold.
    pub fn cancel_actions(&self) {
        let id = self.id;
        self.shard.run(move |sh| {
            sh.with_cx(id, |b, cx| {
                let mut r = std::mem::take(&mut b.actions);
                r.abort(b, cx, "cancelled");
                b.actions = r;
                b.mouse_plan = None;
            });
        });
    }

    // ── waiting ──

    /// Block until the condition holds, the timeout passes, or the bot disconnects.
    pub fn wait(&self, cond: Condition, timeout: Duration) -> Result<WaitResult, Error> {
        let (tx, rx) = std::sync::mpsc::channel();
        self.wait_then(cond, timeout, move |r, _| {
            let _ = tx.send(r);
        });
        rx.recv_timeout(timeout + CALL_TIMEOUT).map_err(|_| Error::Gone)
    }
    /// Like `wait`, but calls `done` on the shard thread instead of blocking.
    pub fn wait_then(&self, cond: Condition, timeout: Duration, done: impl FnOnce(WaitResult, &BotCore) + Send + 'static) {
        let id = self.id;
        self.shard.run(move |sh| {
            let now = sh.now();
            if let Some(b) = sh.bot_mut(id) {
                b.wait(cond, timeout.as_nanos() as u64, now, Box::new(done));
            }
            sh.touch(id);
        });
    }

    // ── state ──

    pub fn state(&self) -> Result<PlayerState, Error> {
        self.with(|b| b.player_state())
    }
    pub fn block_at(&self, x: i32, y: i32, z: i32) -> Result<Option<BlockInfo>, Error> {
        self.with(move |b| b.block_at(x, y, z))
    }
    pub fn raycast(&self, max_distance: f64) -> Result<Option<RayHit>, Error> {
        self.with(move |b| b.raycast(max_distance))
    }
    pub fn entities(&self) -> Result<Vec<EntityInfo>, Error> {
        self.with(|b| b.obs.entities.values().cloned().collect())
    }
    pub fn inventory(&self) -> Result<Vec<Slot>, Error> {
        self.with(|b| b.obs.inventory.clone())
    }
    pub fn screen(&self) -> Result<Option<Screen>, Error> {
        self.with(|b| b.obs.screen.clone())
    }
    /// Chat lines with `seq >= after`.
    pub fn chat_since(&self, after: u64) -> Result<Vec<ChatLine>, Error> {
        self.with(move |b| b.obs.chat.iter().filter(|l| l.seq >= after).cloned().collect())
    }

    // ── connection ──

    /// Close the connection (no reconnect).
    pub fn disconnect(&self) {
        let id = self.id;
        self.shard.run(move |sh| {
            sh.with_cx(id, |b, cx| {
                b.cfg.reconnect_after_ms = None;
                b.close("disconnected by controller", cx);
            });
        });
    }
    /// Connect again after a disconnect.
    pub fn reconnect(&self) {
        let id = self.id;
        self.shard.run(move |sh| {
            let now = sh.now();
            if let Some(b) = sh.bot_mut(id) {
                if matches!(b.phase, crate::bot::Phase::Closed) {
                    b.phase = crate::bot::Phase::Idle;
                    b.connect_at = now;
                }
            }
            sh.touch(id);
        });
    }
}
