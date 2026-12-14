//! The client's clocks: the 20 Hz tick timer, the server-controlled tick rate and the frame pacer.
//! Everything here is documented, with the vanilla code it models, in `crates/driver/TIMING.md`.

/// Small, fast, seedable generator (splitmix64 seeded xoshiro256++). One per bot, so a bot's
/// timing is reproducible from its seed and bots never share a sequence.
#[derive(Clone, Debug)]
pub struct Rng {
    s: [u64; 4],
}

impl Rng {
    pub fn new(seed: u64) -> Rng {
        let mut z = seed;
        let mut next = || {
            z = z.wrapping_add(0x9E3779B97F4A7C15);
            let mut x = z;
            x = (x ^ (x >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
            x = (x ^ (x >> 27)).wrapping_mul(0x94D049BB133111EB);
            x ^ (x >> 31)
        };
        Rng { s: [next(), next(), next(), next()] }
    }
    #[inline]
    pub fn next_u64(&mut self) -> u64 {
        let s = &mut self.s;
        let r = s[0].wrapping_add(s[3]).rotate_left(23).wrapping_add(s[0]);
        let t = s[1] << 17;
        s[2] ^= s[0];
        s[3] ^= s[1];
        s[1] ^= s[2];
        s[0] ^= s[3];
        s[2] ^= t;
        s[3] = s[3].rotate_left(45);
        r
    }
    /// Uniform in [0, 1).
    #[inline]
    pub fn f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 * (1.0 / (1u64 << 53) as f64)
    }
    /// Uniform in [lo, hi).
    #[inline]
    pub fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.f64()
    }
    /// Uniform integer in [lo, hi] (inclusive).
    pub fn int(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next_u64() % ((hi - lo + 1) as u64)) as i64
    }
    /// Standard normal (Box-Muller; one value per call is plenty here).
    pub fn normal(&mut self) -> f64 {
        let u = (1.0 - self.f64()).max(1e-300);
        let v = self.f64();
        (-2.0 * u.ln()).sqrt() * (std::f64::consts::TAU * v).cos()
    }
    /// Log-normal with the given median and sigma of the underlying normal.
    pub fn lognormal(&mut self, median: f64, sigma: f64) -> f64 {
        median * (sigma * self.normal()).exp()
    }
}

/// `DeltaTracker.Timer`, the parts that decide how many ticks a frame runs.
///
/// Arithmetic is kept in `f32` exactly as in Java so tick boundaries fall on the same frames a
/// real client's would for the same sequence of `Util.getMillis()` readings.
#[derive(Clone, Debug)]
pub struct DeltaTimer {
    pub delta_ticks: f32,
    pub delta_tick_residual: f32,
    last_ms: i64,
    ms_per_tick: f32,
}

impl DeltaTimer {
    /// `new Timer(ticksPerSecond, currentMs, ...)`.
    pub fn new(ticks_per_second: f32, current_ms: i64) -> DeltaTimer {
        DeltaTimer { delta_ticks: 0.0, delta_tick_residual: 0.0, last_ms: current_ms, ms_per_tick: 1000.0 / ticks_per_second }
    }
    pub fn ms_per_tick(&self) -> f32 {
        self.ms_per_tick
    }
    pub fn last_ms(&self) -> i64 {
        self.last_ms
    }
    /// `advanceGameTime(currentMs)` with `targetMsptProvider.apply(msPerTick)` already evaluated
    /// to `target_mspt`. Returns the uncapped tick count; `Minecraft.runTick` runs `min(10, n)`.
    #[inline]
    pub fn advance_game_time(&mut self, current_ms: i64, target_mspt: f32) -> i32 {
        self.delta_ticks = (current_ms - self.last_ms) as f32 / target_mspt;
        self.last_ms = current_ms;
        self.delta_tick_residual += self.delta_ticks;
        let ticks = self.delta_tick_residual as i32;
        self.delta_tick_residual -= ticks as f32;
        ticks
    }
    /// What `advance_game_time` would return, without changing anything.
    #[inline]
    pub fn peek(&self, current_ms: i64, target_mspt: f32) -> i32 {
        (self.delta_tick_residual + (current_ms - self.last_ms) as f32 / target_mspt) as i32
    }
    /// A millisecond before which no frame can run a tick (a lower bound, used to skip frames
    /// that would do nothing; the frame at that time is still checked with `peek`).
    #[inline]
    pub fn earliest_tick_ms(&self, target_mspt: f32) -> i64 {
        let need = (1.0 - self.delta_tick_residual) * target_mspt;
        self.last_ms + (need as i64 - 1).max(0)
    }
}

/// `TickRateManager` as the client keeps it (`ClientboundTickingStatePacket`,
/// `ClientboundTickingStepPacket`).
#[derive(Clone, Debug)]
pub struct TickRate {
    pub tickrate: f32,
    nanoseconds_per_tick: i64,
    pub frozen_ticks_to_run: i32,
    run_game_elements: bool,
    pub is_frozen: bool,
}

impl Default for TickRate {
    fn default() -> Self {
        TickRate { tickrate: 20.0, nanoseconds_per_tick: 1_000_000_000 / 20, frozen_ticks_to_run: 0, run_game_elements: true, is_frozen: false }
    }
}

impl TickRate {
    /// `setTickRate`.
    pub fn set_tick_rate(&mut self, rate: f32) {
        self.tickrate = rate.max(1.0);
        self.nanoseconds_per_tick = (1_000_000_000f64 / self.tickrate as f64) as i64;
    }
    /// `millisecondsPerTick`.
    pub fn milliseconds_per_tick(&self) -> f32 {
        self.nanoseconds_per_tick as f32 / 1_000_000f32
    }
    pub fn runs_normally(&self) -> bool {
        self.run_game_elements
    }
    /// `tick()`, called at the top of `Minecraft.tick()` while a level exists.
    pub fn tick(&mut self) {
        self.run_game_elements = !self.is_frozen || self.frozen_ticks_to_run > 0;
        if self.frozen_ticks_to_run > 0 {
            self.frozen_ticks_to_run -= 1;
        }
    }
    /// `Minecraft.getTickTargetMillis(default)`.
    #[inline]
    pub fn target_mspt(&self, default_mspt: f32, has_level: bool) -> f32 {
        if has_level && self.run_game_elements {
            default_mspt.max(self.milliseconds_per_tick())
        } else {
            default_mspt
        }
    }
}

/// How fast the bot "renders". See TIMING.md, "Frames".
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FrameRate {
    /// `options.framerateLimit` below 260 (or vsync at this refresh rate): `FramerateLimiter`
    /// holds every frame to `1e9 / fps` ns from the end of the previous one.
    Limited(u32),
    /// "Unlimited": a frame lasts as long as rendering takes; `mean_fps` is what the machine reaches.
    Unlimited { mean_fps: f64 },
    /// Test mode: 1000 frames per second, no jitter, no hitches. Ticks land within 1 ms of their
    /// ideal time. Not something a real client looks like.
    Fast,
}

/// Frame pacing parameters of one bot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameModel {
    pub rate: FrameRate,
    /// Median of the limiter's overshoot past its target (ns), log-normal with sigma 0.6.
    pub overshoot_ns: f64,
    /// Chance per frame of a hitch (GC pause, chunk upload, shader compile).
    pub hitch_prob: f64,
    /// Median extra duration of a hitch in ms (log-normal, sigma 0.7).
    pub hitch_ms: f64,
}

impl FrameModel {
    pub const fn limited(fps: u32) -> FrameModel {
        FrameModel { rate: FrameRate::Limited(fps), overshoot_ns: 60_000.0, hitch_prob: 0.002, hitch_ms: 14.0 }
    }
    pub const fn unlimited(mean_fps: f64) -> FrameModel {
        FrameModel { rate: FrameRate::Unlimited { mean_fps }, overshoot_ns: 0.0, hitch_prob: 0.002, hitch_ms: 14.0 }
    }
    pub const fn fast() -> FrameModel {
        FrameModel { rate: FrameRate::Fast, overshoot_ns: 0.0, hitch_prob: 0.0, hitch_ms: 0.0 }
    }
    /// An ordinary player's setup, picked from the bot's seed: mostly monitor refresh rates.
    pub fn ordinary(rng: &mut Rng) -> FrameModel {
        // (fps, weight): 60 Hz vsync is vanilla's default; the rest are common monitors and the
        // popular explicit limits.
        const CHOICES: [(u32, u32); 6] = [(60, 40), (75, 6), (100, 6), (120, 16), (144, 26), (165, 6)];
        let total: u32 = CHOICES.iter().map(|c| c.1).sum();
        let mut pick = (rng.next_u64() % total as u64) as u32;
        for (fps, w) in CHOICES {
            if pick < w {
                return FrameModel::limited(fps);
            }
            pick -= w;
        }
        FrameModel::limited(60)
    }
    /// Nominal frame period in ns.
    pub fn period_ns(&self) -> u64 {
        match self.rate {
            FrameRate::Limited(fps) => 1_000_000_000 / fps.max(1) as u64,
            FrameRate::Unlimited { mean_fps } => (1e9 / mean_fps.max(1.0)) as u64,
            FrameRate::Fast => 1_000_000,
        }
    }
    /// Start of the frame after the one that started at `start` (all in ns).
    pub fn next_frame(&self, start: u64, rng: &mut Rng) -> u64 {
        let d = match self.rate {
            FrameRate::Fast => return start + 1_000_000,
            FrameRate::Limited(_) => self.period_ns() as f64 + if self.overshoot_ns > 0.0 { rng.lognormal(self.overshoot_ns, 0.6) } else { 0.0 },
            FrameRate::Unlimited { .. } => rng.lognormal(self.period_ns() as f64, 0.12),
        };
        let hitch = if self.hitch_prob > 0.0 && rng.f64() < self.hitch_prob { rng.lognormal(self.hitch_ms * 1e6, 0.7) } else { 0.0 };
        start + (d + hitch).max(100_000.0) as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timer_runs_twenty_ticks_per_second() {
        let mut t = DeltaTimer::new(20.0, 0);
        let mut ticks = 0;
        // 144 fps for ten seconds, millisecond-quantised like Util.getMillis().
        let mut ns = 0u64;
        while ns < 10_000_000_000 {
            ns += 1_000_000_000 / 144;
            ticks += t.advance_game_time((ns / 1_000_000) as i64, 50.0);
        }
        assert!((199..=200).contains(&ticks), "{ticks}");
    }

    #[test]
    fn stall_yields_backlog_and_peek_agrees() {
        let mut t = DeltaTimer::new(20.0, 1000);
        assert_eq!(t.peek(1049, 50.0), 0);
        assert_eq!(t.peek(1050, 50.0), 1);
        assert_eq!(t.advance_game_time(1049, 50.0), 0);
        // A 2 s stall: 40 ticks owed, runTick runs min(10, 40) and the rest is dropped.
        assert_eq!(t.peek(3049, 50.0), 40);
        assert_eq!(t.advance_game_time(3049, 50.0), 40);
        assert!(t.delta_tick_residual > 0.97);
    }

    #[test]
    fn earliest_tick_is_a_lower_bound() {
        let mut t = DeltaTimer::new(20.0, 0);
        let mut rng = Rng::new(7);
        let mut ms = 0i64;
        for _ in 0..10_000 {
            let lb = t.earliest_tick_ms(50.0);
            for probe in ms..lb {
                assert_eq!(t.peek(probe, 50.0), 0, "ms={ms} probe={probe} lb={lb} res={}", t.delta_tick_residual);
            }
            ms += rng.int(1, 30);
            t.advance_game_time(ms, 50.0);
        }
    }

    #[test]
    fn slow_tick_rate_stretches_ticks_fast_rate_does_not() {
        let mut r = TickRate::default();
        r.set_tick_rate(10.0);
        assert_eq!(r.target_mspt(50.0, true), 100.0);
        r.set_tick_rate(100.0);
        assert_eq!(r.target_mspt(50.0, true), 50.0);
        r.set_tick_rate(0.1);
        assert_eq!(r.tickrate, 1.0);
        r.is_frozen = true;
        r.tick();
        assert!(!r.runs_normally());
        assert_eq!(r.target_mspt(50.0, true), 50.0);
    }

    #[test]
    fn limited_frames_average_their_period() {
        let m = FrameModel::limited(60);
        let mut rng = Rng::new(1);
        let mut t = 0u64;
        for _ in 0..6000 {
            t = m.next_frame(t, &mut rng);
        }
        let avg = t as f64 / 6000.0 / 1e6;
        assert!(avg > 16.6 && avg < 17.2, "{avg}");
    }
}
