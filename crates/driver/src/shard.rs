//! A shard: one thread, one epoll instance, many bots. Bots never move between shards and no
//! bot state is shared, so the hot path takes no locks.

use crate::bot::{BotCore, BotId, Cx, Event, Phase};
use mio::{Events, Interest, Poll, Token, Waker};
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, SyncSender, TrySendError};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(crate) enum Cmd {
    Run(Box<dyn FnOnce(&mut Shard) + Send>),
    /// A bot stopped reading before its socket was drained: call it again.
    Kick(BotId),
    Stop,
}

/// How other threads reach a shard.
#[derive(Clone)]
pub struct ShardHandle {
    pub(crate) tx: Sender<Cmd>,
    pub(crate) waker: Arc<Waker>,
    /// Set while a wake-up is already on its way, so a burst of commands costs one `eventfd` write.
    pub(crate) pending: Arc<AtomicBool>,
    pub(crate) index: usize,
    pub(crate) count: usize,
    pub(crate) pool: Arc<crate::blocking::Pool>,
}

impl ShardHandle {
    pub(crate) fn send(&self, c: Cmd) -> bool {
        if self.tx.send(c).is_err() {
            return false;
        }
        if !self.pending.swap(true, Ordering::AcqRel) {
            let _ = self.waker.wake();
        }
        true
    }
    /// Run a closure on the shard thread.
    pub fn run(&self, f: impl FnOnce(&mut Shard) + Send + 'static) -> bool {
        self.send(Cmd::Run(Box::new(f)))
    }
    pub(crate) fn kick(&self, id: BotId) {
        let _ = self.tx.send(Cmd::Kick(id));
        if !self.pending.swap(true, Ordering::AcqRel) {
            let _ = self.waker.wake();
        }
    }
    /// Run blocking work (HTTP, disk, DNS) on the worker pool, then hand its result to the bot on
    /// its own shard thread. `done` is skipped if the bot no longer exists.
    pub fn blocking<R: Send + 'static>(&self, bot: BotId, work: impl FnOnce() -> R + Send + 'static, done: impl FnOnce(&mut BotCore, &mut Cx, R) + Send + 'static) {
        let me = self.clone();
        self.pool.spawn(move || {
            let r = work();
            me.run(move |sh| {
                sh.with_cx(bot, |b, cx| done(b, cx, r));
                sh.dispatch_events();
            });
        });
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ShardStats {
    pub bots: usize,
    pub online: usize,
    pub spawned: usize,
    /// CPU time this shard's thread has used, ns.
    pub cpu_ns: u64,
    pub loops: u64,
    pub bytes_in: u64,
    pub bytes_out: u64,
    pub packets_in: u64,
    pub packets_out: u64,
    pub writes: u64,
    pub frames_run: u64,
    pub frames_skipped: u64,
    pub late_frames: u64,
    pub max_late_ns: u64,
    pub dropped_ticks: u64,
    pub ticks: u64,
    pub events_dropped: u64,
}

impl ShardStats {
    pub fn add(&mut self, o: &ShardStats) {
        self.bots += o.bots;
        self.online += o.online;
        self.spawned += o.spawned;
        self.cpu_ns += o.cpu_ns;
        self.loops += o.loops;
        self.bytes_in += o.bytes_in;
        self.bytes_out += o.bytes_out;
        self.packets_in += o.packets_in;
        self.packets_out += o.packets_out;
        self.writes += o.writes;
        self.frames_run += o.frames_run;
        self.frames_skipped += o.frames_skipped;
        self.late_frames += o.late_frames;
        self.max_late_ns = self.max_late_ns.max(o.max_late_ns);
        self.dropped_ticks += o.dropped_ticks;
        self.ticks += o.ticks;
        self.events_dropped += o.events_dropped;
    }
}

struct Sub {
    mask: u32,
    tx: SyncSender<(BotId, Event)>,
}

pub struct Shard {
    poll: Poll,
    bots: Vec<Option<Box<BotCore>>>,
    /// (wake time, local index); stale entries are skipped by comparing with `BotCore::sched`.
    heap: BinaryHeap<Reverse<(u64, u32)>>,
    rx: Receiver<Cmd>,
    rbuf: Vec<u8>,
    events_out: Vec<(BotId, Event)>,
    subs: Vec<Sub>,
    wanted: u32,
    epoch: Instant,
    pub handle: ShardHandle,
    loops: u64,
    events_dropped: u64,
    /// Totals of bots that were removed.
    retired: ShardStats,
    /// Last time (shard ns) we checked whether to release freed heap pages back to the OS.
    last_trim_ns: u64,
    /// Peak sum of live entities across bots on this shard since the last heap trim.
    peak_entities: usize,
    stop: bool,
}

const WAKER: Token = Token(usize::MAX);

pub(crate) struct ShardSeed {
    poll: Poll,
    rx: Receiver<Cmd>,
    handle: ShardHandle,
}

fn thread_cpu_ns() -> u64 {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: plain syscall writing into a local.
    unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) };
    ts.tv_sec as u64 * 1_000_000_000 + ts.tv_nsec as u64
}

impl Shard {
    /// The parts of a shard that other threads need, made before its thread starts. The shard
    /// itself is built on its own thread (`Shard::start`): bots are not `Send` and never leave it.
    pub(crate) fn prepare(index: usize, count: usize, pool: Arc<crate::blocking::Pool>) -> std::io::Result<(ShardSeed, ShardHandle)> {
        let poll = Poll::new()?;
        let waker = Arc::new(Waker::new(poll.registry(), WAKER)?);
        let (tx, rx) = std::sync::mpsc::channel();
        let handle = ShardHandle { tx, waker, pending: Arc::new(AtomicBool::new(false)), index, count, pool };
        Ok((ShardSeed { poll, rx, handle: handle.clone() }, handle))
    }

    pub(crate) fn start(seed: ShardSeed, epoch: Instant) {
        let shard = Shard {
            poll: seed.poll,
            bots: Vec::new(),
            heap: BinaryHeap::new(),
            rx: seed.rx,
            rbuf: vec![0u8; 256 << 10],
            events_out: Vec::new(),
            subs: Vec::new(),
            wanted: crate::bot::EV_LIFECYCLE,
            epoch,
            handle: seed.handle,
            loops: 0,
            events_dropped: 0,
            retired: ShardStats::default(),
            last_trim_ns: 0,
            peak_entities: 0,
            stop: false,
        };
        shard.run()
    }

    #[inline]
    pub fn now(&self) -> u64 {
        self.epoch.elapsed().as_nanos() as u64
    }
    #[inline]
    fn local(&self, id: BotId) -> usize {
        (id / self.handle.count as u64) as usize
    }
    pub fn bot(&self, id: BotId) -> Option<&BotCore> {
        self.bots.get(self.local(id)).and_then(|b| b.as_deref())
    }
    pub fn bot_mut(&mut self, id: BotId) -> Option<&mut BotCore> {
        let i = self.local(id);
        self.bots.get_mut(i).and_then(|b| b.as_deref_mut())
    }
    pub fn bots(&self) -> impl Iterator<Item = &BotCore> {
        self.bots.iter().filter_map(|b| b.as_deref())
    }

    pub(crate) fn add(&mut self, bot: BotCore) {
        let i = self.local(bot.id);
        if self.bots.len() <= i {
            self.bots.resize_with(i + 1, || None);
        }
        let id = bot.id;
        self.bots[i] = Some(Box::new(bot));
        self.touch(id);
    }

    /// Disconnect (if needed) and forget a bot.
    pub fn remove(&mut self, id: BotId) {
        self.with_cx(id, |b, cx| {
            b.cfg.reconnect_after_ms = None;
            b.close("removed", cx)
        });
        let i = self.local(id);
        if let Some(Some(b)) = self.bots.get_mut(i).map(|b| b.take()) {
            let mut s = ShardStats::default();
            Self::count_bot(&mut s, &b);
            s.bots = 0;
            s.online = 0;
            s.spawned = 0;
            self.retired.add(&s);
            self.peak_entities = self.peak_entities.max(256);
        }
        self.dispatch_events();
    }

    /// Subscribe to events from every bot on this shard. Events are dropped (and counted) when
    /// the subscriber falls `SUB_QUEUE` events behind.
    pub fn subscribe(&mut self, mask: u32, tx: SyncSender<(BotId, Event)>) {
        self.subs.push(Sub { mask, tx });
        self.wanted = self.subs.iter().fold(crate::bot::EV_LIFECYCLE, |m, s| m | s.mask);
    }

    /// Run `f` on a bot with a shard context, then reschedule it and deliver events.
    pub fn with_cx<R>(&mut self, id: BotId, f: impl FnOnce(&mut BotCore, &mut Cx) -> R) -> Option<R> {
        let i = self.local(id);
        let now = self.now();
        let r = {
            let bot = self.bots.get_mut(i)?.as_deref_mut()?;
            let mut cx = Cx { now, rbuf: &mut self.rbuf, events: &mut self.events_out, wanted: self.wanted };
            f(bot, &mut cx)
        };
        self.reschedule(i);
        Some(r)
    }

    /// Bring a bot's frame clock up to now before a controller touches it (see
    /// `BotCore::run_due_frames`).
    pub fn catch_up(&mut self, id: BotId) {
        self.with_cx(id, |b, cx| b.run_due_frames(cx));
    }

    /// Something outside the event loop changed this bot (input queued, action added): make sure
    /// its wake time is right.
    pub fn touch(&mut self, id: BotId) {
        let i = self.local(id);
        self.reschedule(i);
    }

    fn reschedule(&mut self, i: usize) {
        let Some(Some(bot)) = self.bots.get_mut(i) else { return };
        let wake = bot.next_wake();
        if wake != bot.sched {
            bot.sched = wake;
            if wake != u64::MAX {
                self.heap.push(Reverse((wake, i as u32)));
            }
        }
    }

    fn maybe_trim_heap(&mut self, now: u64) {
        if now.saturating_sub(self.last_trim_ns) < 5_000_000_000 {
            return;
        }
        self.last_trim_ns = now;
        let cur: usize = self.bots().map(|b| b.client.entities.store.len()).sum();
        if cur > self.peak_entities {
            self.peak_entities = cur;
            return;
        }
        if self.peak_entities >= 256 && cur * 2 < self.peak_entities {
            self.peak_entities = cur;
            #[cfg(all(target_os = "linux", target_env = "gnu"))]
            // SAFETY: glibc's malloc_trim(0) is thread-safe and returns freed arena pages to the OS.
            unsafe {
                libc::malloc_trim(0);
            }
        }
    }

    fn dispatch_events(&mut self) {
        if self.events_out.is_empty() {
            return;
        }
        if self.subs.is_empty() {
            self.events_out.clear();
            return;
        }
        let mut dead = false;
        for (id, ev) in self.events_out.drain(..) {
            let bit = ev.bit();
            for s in &mut self.subs {
                if s.mask & bit == 0 {
                    continue;
                }
                match s.tx.try_send((id, ev.clone())) {
                    Ok(()) => {}
                    Err(TrySendError::Full(_)) => self.events_dropped += 1,
                    Err(TrySendError::Disconnected(_)) => {
                        s.mask = 0;
                        dead = true;
                    }
                }
            }
        }
        if dead {
            self.subs.retain(|s| s.mask != 0);
            self.wanted = self.subs.iter().fold(crate::bot::EV_LIFECYCLE, |m, s| m | s.mask);
        }
    }

    fn count_bot(s: &mut ShardStats, b: &BotCore) {
        s.bots += 1;
        s.online += (b.phase == Phase::Online) as usize;
        s.spawned += (b.phase == Phase::Online && b.spawned()) as usize;
        s.bytes_in += b.stats.bytes_in;
        s.bytes_out += b.stats.bytes_out;
        s.packets_in += b.stats.packets_in;
        s.packets_out += b.stats.packets_out;
        s.writes += b.stats.writes;
        s.frames_run += b.stats.frames_run;
        s.frames_skipped += b.stats.frames_skipped;
        s.late_frames += b.stats.late_frames;
        s.max_late_ns = s.max_late_ns.max(b.stats.max_late_ns);
        s.dropped_ticks += b.stats.dropped_ticks;
        s.ticks += b.ticks;
    }

    /// Totals for this shard. Call on the shard thread (`cpu_ns` is the calling thread's).
    pub fn stats(&self) -> ShardStats {
        let mut s = self.retired;
        for b in self.bots() {
            Self::count_bot(&mut s, b);
        }
        s.cpu_ns = thread_cpu_ns();
        s.loops = self.loops;
        s.events_dropped = self.events_dropped;
        s
    }

    fn start_connect(&mut self, i: usize, now: u64) {
        let Some(Some(bot)) = self.bots.get_mut(i) else { return };
        let res = bot.connect(now).and_then(|()| {
            let sock = bot.sock.as_mut().expect("connect opened a socket");
            self.poll.registry().register(sock, Token(i), Interest::READABLE | Interest::WRITABLE)
        });
        if let Err(e) = res {
            let mut cx = Cx { now, rbuf: &mut self.rbuf, events: &mut self.events_out, wanted: self.wanted };
            bot.phase = Phase::Connecting;
            bot.close(&format!("connect: {e}"), &mut cx);
        }
    }

    fn run(mut self) {
        let mut events = Events::with_capacity(1024);
        while !self.stop {
            self.loops += 1;
            // Sleep until the next wake time (mio rounds up to a millisecond).
            let timeout = loop {
                match self.heap.peek() {
                    None => break None,
                    Some(Reverse((t, i))) => {
                        let stale = !matches!(self.bots.get(*i as usize), Some(Some(b)) if b.sched == *t);
                        if stale {
                            self.heap.pop();
                            continue;
                        }
                        break Some(Duration::from_nanos(t.saturating_sub(self.now())));
                    }
                }
            };
            if let Err(e) = self.poll.poll(&mut events, timeout) {
                if e.kind() != std::io::ErrorKind::Interrupted {
                    eprintln!("golem shard {}: poll failed: {e}", self.handle.index);
                    break;
                }
            }
            let now = self.now();
            let mut woken = false;
            for ev in events.iter() {
                if ev.token() == WAKER {
                    woken = true;
                    continue;
                }
                let i = ev.token().0;
                if let Some(Some(bot)) = self.bots.get_mut(i) {
                    let mut cx = Cx { now, rbuf: &mut self.rbuf, events: &mut self.events_out, wanted: self.wanted };
                    let readable = ev.is_readable() || ev.is_read_closed() || ev.is_error();
                    bot.on_io(readable, ev.is_writable(), &mut cx);
                    self.reschedule(i);
                }
            }
            if woken {
                self.handle.pending.store(false, Ordering::Release);
                while let Ok(c) = self.rx.try_recv() {
                    match c {
                        Cmd::Run(f) => f(&mut self),
                        Cmd::Kick(id) => {
                            self.with_cx(id, |b, cx| b.on_io(true, false, cx));
                        }
                        Cmd::Stop => self.stop = true,
                    }
                }
            }
            // Timers.
            let now = self.now();
            while let Some(Reverse((t, i))) = self.heap.peek().copied() {
                if t > now {
                    break;
                }
                self.heap.pop();
                let i = i as usize;
                let Some(Some(bot)) = self.bots.get_mut(i) else { continue };
                if bot.sched != t {
                    continue;
                }
                bot.sched = u64::MAX;
                if bot.phase == Phase::Idle {
                    if now >= bot.connect_at {
                        self.start_connect(i, now);
                    }
                } else {
                    let mut cx = Cx { now, rbuf: &mut self.rbuf, events: &mut self.events_out, wanted: self.wanted };
                    bot.on_timer(&mut cx);
                }
                self.reschedule(i);
            }
            self.dispatch_events();
            self.maybe_trim_heap(now);
        }
        // Close every connection on the way out.
        let now = self.now();
        for b in self.bots.iter_mut().flatten() {
            let mut cx = Cx { now, rbuf: &mut self.rbuf, events: &mut self.events_out, wanted: self.wanted };
            b.cfg.reconnect_after_ms = None;
            b.close("runtime stopped", &mut cx);
        }
        self.dispatch_events();
    }
}
