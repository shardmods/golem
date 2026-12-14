//! `TickRateManager` of the client level (`/tick freeze`, `/tick step`, `/tick rate`):
//! `ClientboundTickingStatePacket` / `ClientboundTickingStepPacket`.
//!
//! What it changes on the client: `Minecraft.tick()` calls [`TickRate::tick`] first;
//! `ClientLevel.tickEntities()` skips frozen entities (not players and carrying no player);
//! `ClientLevel.tick()` stops the world border and the clock while not running normally; 26.3's
//! stepped interpolation runs at `tickrate / 20` above 20 TPS; and the frame timer
//! (`Minecraft.getTickTargetMillis`) uses [`TickRate::tick_target_millis`] (the driver's loop).

/// `TickRateManager`
#[derive(Clone, Copy, Debug)]
pub struct TickRate {
    pub tickrate: f32,
    pub nanoseconds_per_tick: i64,
    pub frozen_ticks_to_run: i32,
    pub run_game_elements: bool,
    pub is_frozen: bool,
}

impl Default for TickRate {
    fn default() -> Self {
        TickRate { tickrate: 20.0, nanoseconds_per_tick: 1_000_000_000 / 20, frozen_ticks_to_run: 0, run_game_elements: true, is_frozen: false }
    }
}

impl TickRate {
    /// `setTickRate(rate)`
    pub fn set_tick_rate(&mut self, rate: f32) {
        self.tickrate = golem_math::java::maxf(rate, 1.0);
        self.nanoseconds_per_tick = (1_000_000_000f64 / self.tickrate as f64) as i64;
    }

    /// `tick()`: once at the start of every `Minecraft.tick()` with a level (not paused).
    pub fn tick(&mut self) {
        self.run_game_elements = !self.is_frozen || self.frozen_ticks_to_run > 0;
        if self.frozen_ticks_to_run > 0 {
            self.frozen_ticks_to_run -= 1;
        }
    }

    /// `runsNormally()`
    pub fn runs_normally(&self) -> bool {
        self.run_game_elements
    }

    /// `millisecondsPerTick()`
    pub fn milliseconds_per_tick(&self) -> f32 {
        self.nanoseconds_per_tick as f32 / 1_000_000f32
    }

    /// `Minecraft.getTickTargetMillis(defaultTickTargetMillis)`: the frame timer's tick length.
    pub fn tick_target_millis(&self, default_tick_target_millis: f32) -> f32 {
        if self.runs_normally() {
            golem_math::java::maxf(default_tick_target_millis, self.milliseconds_per_tick())
        } else {
            default_tick_target_millis
        }
    }

    /// `ClientLevel.getRelativeTickSpeed()` (26.3)
    pub fn relative_tick_speed(&self) -> f32 {
        if self.tickrate > 20.0 { self.tickrate / 20.0 } else { 1.0 }
    }
}
