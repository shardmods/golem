# Timing model

What a server can observe about a client's timing, the vanilla code that produces it, and how the
driver reproduces it. Source references are to `ref/src/26.2/net/minecraft/...`; the same classes
were compared on 26.1.2 and 26.3 where noted. Measurements come from the tapes in
`lab/tapes/26.2/*.tape` (38 recordings of the real client) with
`python3 crates/driver/tools/measure_tapes.py lab/tapes/26.2/*.tape`.

One caveat about every measurement here: the lab client runs under Xvfb with software rendering,
so its frames are those of a slow machine, especially while joining. Counts of frames and ticks
carry over to a normal machine; durations in milliseconds mostly do not.

## Two threads, one shard

Vanilla has a netty event loop and the main ("render") thread. The driver runs both roles of a
bot on one shard thread, at different moments:

| vanilla | driver (`src/bot.rs`) |
|---|---|
| netty reads the socket, decodes, calls the listener; handlers without `ensureRunningOnSameThread` run right there | `BotCore::on_readable` → `Client::on_frame_received` as soon as epoll reports bytes |
| `Minecraft.runTick(true)`, once per frame | `BotCore::frame`, at the frame times the pacer produces |

So replies vanilla sends from the netty thread leave at once, whatever the frame clock says:
`keep_alive`, `chunk_batch_received`, and everything in login. Everything else (`ping` → `pong`,
teleport confirmations, the configuration replies) waits for the next frame, as in vanilla. Which
packets are which is decided by `Client::handled_off_thread` (the tape's `PacketIn` flag 1).

## A frame

`Minecraft.runTick` (Minecraft.java:1145), in order, and `BotCore::frame`:

1. Input events. GLFW/SDL events are polled at the end of the previous frame, so they are in
   effect before this frame's ticks and never land between two ticks of one frame. The driver
   delivers queued `InputEvent`s (and steps the action layer) at the start of the frame.
2. `int ticksToDo = deltaTracker.advanceGameTime(Util.getMillis())`: the clock is read **before**
   packets are handled.
3. `packetProcessor.processQueuedPackets()` → `Client::run_frame`.
4. `for (i < Math.min(10, ticksToDo)) tick()` → `Client::tick`. Packets are flushed after each tick.
5. `mouseHandler.handleAccumulatedMovement()`: the frame's mouse movement becomes one `turnPlayer`
   call → one `InputEvent::Turn`. Rotation is therefore accumulated in `f32` frame by frame, as
   on a real client, not once per tick.
6. Render. The only server-visible effect is `player_loaded` (below).

### The tick timer

`DeltaTracker.Timer.advanceGameTime` is ported literally in `timing::DeltaTimer` (same `f32`
arithmetic, same millisecond clock):

```java
this.deltaTicks = (float)(currentMs - this.lastMs) / this.targetMsptProvider.apply(this.msPerTick);
this.lastMs = currentMs;
this.deltaTickResidual += this.deltaTicks;
int ticks = (int)this.deltaTickResidual;
this.deltaTickResidual -= ticks;
```

Consequences, all reproduced:

* Ticks happen on frame boundaries. A tick is "due" every 50 ms but runs at the first frame after
  that, so tick-to-tick intervals jitter by up to one frame period: at 144 fps (6.94 ms frames) a
  server sees intervals of 48.6 and 55.6 ms that average 50 ms.
* `Util.getMillis()` is `System.nanoTime() / 1_000_000`: whole milliseconds, with a phase that
  is arbitrary per process. Each bot gets its own clock offset.
* After a stall the timer owes every missed tick, `runTick` runs at most 10 of them in that frame
  and the rest are dropped: a 2 s freeze yields a burst of 10 ticks, not 40. The driver does the
  same when a shard falls behind (`Stats::dropped_ticks`, `late_frames`).
* The timer exists from client start (`new Timer(20.0F, 0L, ...)`) and ticks through the menus, so
  at the moment of connecting its phase is random. The driver starts each connection with a random
  residual in [0, 1).
* Tick rate: `Minecraft.getTickTargetMillis` returns `max(50, tickRateManager.millisecondsPerTick())`
  while the level "runs normally", else 50. A server tick rate below 20 slows the client's
  ticks down; a rate above 20 does not speed them up. When the server freezes ticking
  (`ticking_state.is_frozen`) the client's own timer goes back to 50 ms and the local player keeps
  ticking (`TickRateManager.isEntityFrozen` exempts players). The client crate keeps the
  `TickRateManager` (`entities::tickrate`); the frame timer reads its `tick_target_millis`;
  `ticking_state` and `ticking_step` are main-thread packets, so a change applies from the frame
  after the one that handled it. A new level (login, respawn) starts from the defaults.
* Pause (`updatePauseState`) only happens with an integrated server; it never applies here.

### Frame pacing

`timing::FrameModel` produces the frame start times. A per-bot setting (`BotConfig::frame`,
`fps` on the wire):

| setting | models | interval |
|---|---|---|
| `Limited(fps)` (default) | `FramerateLimiter.limitDisplayFPS`, or vsync | `1e9/fps` ns after the previous frame ended, plus a small log-normal overshoot (median 60 µs: the limiter sleeps to within ~0.5 ms and spins the rest), plus hitches |
| `Unlimited { mean_fps }` | "Unlimited" (limit ≥ 260): render-bound | log-normal around `1/mean_fps`, sigma 12 % |
| `Fast` | nothing real; for tests | exactly 1 ms, no jitter, no hitches |

`limitDisplayFPS` sets `lastFrameTime` to the time the wait *ended*, so an overrun is not caught up:
the next frame is a full period after the late one. The model does the same.

Default: each bot picks an ordinary setup from its seed: 60 fps (40 %), 144 (26 %), 120 (16 %),
75, 100, 165 (6 % each). 60 is vanilla's default (vsync on a 60 Hz display); the rest are common
monitors. This distribution is a choice, not a measurement.

Hitches: with probability 0.2 % per frame a frame takes an extra log-normal time with median
14 ms. The tapes (60 fps cap, software rendering) show median 16.68 ms, p95 27.2 ms, p99 46.2 ms and
a maximum near 3 s; on them 63.4 % of frames run no tick, 36.3 % one, 0.36 % two or more. A real
GPU has a much thinner tail than software rendering, so the defaults are deliberately milder than
the tapes. All three parameters are per-bot fields.

Not modelled: `FramerateLimitTracker` dropping to 30 fps after a minute without input and to 10 fps
after ten minutes (`InactivityFpsLimit.AFK`; the default is `MINIMIZED`, where it does not happen),
and the long, irregular frames of a client entering a world.

### Frames nobody can see are not run

Most frames of an idle client do nothing: no tick is due, no packet is queued, the mouse has not
moved. The driver does not wake for them. `BotCore::next_wake` is the first frame that has work: the
next frame if a packet arrived, an input is queued or the mouse is moving; otherwise the first
frame at or after the millisecond the timer can next yield a tick. Skipped frames still advance
the tick timer with their own timestamps (`Stats::frames_skipped`), so the `f32` residual, and
with it which frame each tick falls on, is exactly what running them would have given. This is
what makes thousands of 144 fps bots cheap: a bot costs about 20 wake-ups a second, not 144.

Every frame that is run ends with `InputEvent::Frame` (`handleAccumulatedMovement`'s
`turnPlayer(0, 0)` when the mouse did not move, and a screen's per-frame hover and drag handling).
On foot with no screen open that call changes nothing, so skipping the frame is still exact; while
the player rides a vehicle (the zero turn re-rounds a passenger's clamped yaw, and repeated
roundings are not idempotent) or a screen is open, every frame is run.

If the shard reaches a frame more than 2 ms late, the bot behaves as a client whose previous
frame overran: the frame starts now (counted in `late_frames`).

The shard sleeps in `epoll_wait` with a millisecond timeout (rounded up), so a frame can start up
to 1 ms after its scheduled time. The frame still reads its scheduled time as "now".

## `player_loaded`

`ClientPacketListener.tick` → `LevelLoadTracker.tickClientLoad`: after `game_event` 13 the client
waits until the renderer has compiled the chunk section the player stands in
(`getPlayerCompiledSectionCallback`, called from the render thread), then sends `player_loaded` in
the next tick. When that happens is not a function of the packet stream. It is real time spent
on the render thread and its compile workers, so the driver models it in milliseconds,
independent of the bot's frame rate.

**What the vanilla code allows** (26.2, `Minecraft.runTick`). In frame F, the queued packets are
handled first: the chunk is applied and its light is queued. Then the client ticks run, then
`renderFrame`. There, `ClientLevel.update()` applies the queued light, and `enableChunkLight`
marks the sections around the chunk dirty. The extract step picks up the dirty sections and the
callback. `LevelRenderer.compileSections` schedules the compile on a worker
(`prioritizeChunkUpdates` defaults to NONE: asynchronous). At the end of the render, finished
meshes are uploaded and `isSectionCompiledAndVisible(camera)` is checked. The player's section
is "nearby" (under 768 squared blocks from the camera), so its fade-in time is 0 and it counts
as visible as soon as its mesh is set. The compile scheduled in frame F can therefore be
reported at the earliest at the end of frame F+1, and `player_loaded` leaves in the first client
tick after that, in frame F+2 or later. The tapes agree: at least 2 frames between the chunk's
frame and `player_loaded`.

The lower bound for a fast client is 2 frames plus the worker's compile of one section plus the
wait for the next tick. At 240 fps that is about 8 ms + a few ms (a flat-world section). At
60 fps it is about 33 ms + a few ms. Either way, `player_loaded` then waits up to 50 ms for the
tick. This is the earliest a GPU client can be; nobody has measured one here.

**Measured** (`tools/load_delay_fit.py`; all lab tapes of 26.1.2, 26.2 and 26.3, plus the
real-client tapes of the GrimAC runs; 349 tapes, 354 joins). t0 is the later of the arrival of
the `level_chunk_with_light` holding the player and of `game_event` 13. The compile finished
between the start of the tick before `player_loaded` and the start of its own tick, and the
delay is the midpoint of that interval.

| | n | min | p10 | median | p90 | max |
|---|---|---|---|---|---|---|
| all | 354 | 138 ms | 257 ms | 597 ms | 1410 ms | 6118 ms |
| 26.1.2 | 82 | 138 | 246 | 416 | 765 | 2473 |
| 26.2 | 190 | 182 | 246 | 606 | 1909 | 6118 |
| 26.3 | 82 | 413 | 540 | 717 | 1060 | 1649 |

Frames from the chunk to `player_loaded`: 2 to 25, median 5. A log-normal fits the midpoints with
median 610.3 ms and sigma 0.652 (mu 6.414 in ln ms). Its quantiles match the data from p5 to p90
within 10 %. The data's top 5 % is heavier (p99 3.5 s against 2.8 s).

**The lab client renders in software** (Mesa llvmpipe under Xvfb, 640x480). Its compile and
frames are slow, so a real GPU client is probably much faster than this distribution's low end,
down to the bound above. The model reproduces the lab client. That is the only client measured,
and the one whose joins the GrimAC comparison checked.

**Model** (`BotCore::model_section_compile`, `SectionCompile`). Once the client waits for the
player's section and has the player's chunk, the section counts as compiled after a delay drawn
from that log-normal and clipped below at a floor. The default floor is the measured minimum,
138 ms. The callback is reported in the first frame after the delay; `player_loaded` leaves in
the following tick. The delays come from their own random stream, seeded from the bot's seed,
so a bot's joins repeat run to run whatever else it did. Per bot: `section_compile` = `measured`
(default), a fixed number of milliseconds, or `immediate`, plus `section_compile_floor_ms`. Set
the floor to about 10-40 ms to stand in for a GPU client. `immediate` (the first frame with the
chunk) is for tests and benchmarks only; a server can see it (README, "Anticheat"). The 30 s
timeout of `LevelLoadTracker` is in the client crate.

Before 2026-11-11 the model counted 3 to 5 frames plus a 35 ms compile. At 1 ms frames that sent
`player_loaded` 33-81 ms after the chunk, faster than any recorded client. In 8 of 30 synced
replays that beat GrimAC's transaction for the chunk, and Grim answered with two resyncs.

The loading screen (`LevelLoadingScreen`) closes in the same tick (`LevelLoadingScreen.tick` →
`onClose`; on the tapes the `Screen ""` record directly follows `player_loaded`). Until then key
presses do not reach the key mappings. The driver tells the client through `InputEvent::Screen`,
the same record a tape replay feeds it (`BotCore::sync_loading_screen`).

## Chunk batches

`ChunkBatchSizeCalculator` answers every `chunk_batch_finished` with
`desiredChunksPerTick = 7_000_000 / aggregatedNanosPerChunk`, where the nanoseconds are measured on
the netty thread between `chunk_batch_start` and `chunk_batch_finished`. On a real client that
interval is inflating and decoding the batch's chunk packets. golem only frames and queues them
there, in microseconds, and would report hundreds of chunks per tick: a value no real client
sends, even though the server clamps what it uses.

Measured on the tapes (1317 batches): 22 µs to 16 ms per chunk, median 124 µs, p10 41 µs, p90
865 µs; reported values 1.6 to 42.6 chunks per tick, median 12.0; the first reply of a connection
is always 2.4 to 5.3 (the calculator starts at 2 ms per chunk and moves at most 3x per batch).
Median chunk packet: 7.3 kB uncompressed.

Model (`ChunkCost::Modelled`, default): each chunk packet in a batch costs
`(25 µs + 9 ns per uncompressed byte) × lognormal(sigma 0.45)`, about 90 µs for a median chunk; the
batch-finished handler sees `max(real elapsed, sum of costs)`. Vanilla's calculator itself (clamp
to 3x, weight up to 49 samples) is ported in the client crate and is what turns this into the
reported number. `ChunkCost::Measured` uses the real elapsed time only (asks the server for its
maximum rate; for load tests).

## Flushing: what reaches the socket together

`Connection.send(packet)` is `send(packet, null, true)`: every send is `channel.writeAndFlush`.
No client code path passes `flush = false`. A send from the main thread is handed to the event
loop (`eventLoop().execute`), which runs the queued sends one by one, each ending in its own
flush, i.e. its own `write` on the socket. `Connection.tick()` also calls `channel.flush()` every
tick, which finds nothing to flush. The socket has `TCP_NODELAY` (`Connection.connect`:
`ChannelOption.TCP_NODELAY, true`).

So a vanilla client issues one `write` per packet, and with Nagle off the kernel normally sends
each as its own segment (Linux may still merge small writes that queue up behind an unsent segment:
autocorking, the same for vanilla and golem). `FlushMode::PerPacket` (default) does exactly that:
one `write` per packet, `TCP_NODELAY` set before connecting. Packets vanilla produces in one tick
are written back to back with nothing in between, so on a quiet connection they can share a
segment on either client.

`FlushMode::PerBurst` writes everything a frame or a read event produced with one `write`, and the
only thing a server could notice is that packets of one tick always arrive in one segment. It is
offered for load tests, but it buys little: measured with 100 walking bots (flat world, vd 8,
`tools/bench.py --move --flush burst`), 20.2 instead of 30.5 writes per bot-second (1.5x fewer)
and no CPU difference within the run-to-run noise (3.32 vs 3.42 ms per bot-second).

Compressed bytes are identical to vanilla's (`tools/compression_check.py`, see README), so segment
sizes match too.

If the socket's send buffer is full, remaining bytes are queued in order and written when epoll
reports room; a bot whose queue passes 4 MB is disconnected ("server stopped reading").

## Inputs and the mouse

Anything a controller does arrives as the input events a tape records (`recorder/TAPE.md`), at
frame boundaries. Mouse movement is whole counts; a planned turn (`mouse::MousePlan`) spreads its
counts over frames along a minimum-jerk speed profile with a Fitts'-law duration
(`0.09 + 0.085·log2(1 + counts/30)` s, ±15 %) and a slight sideways bow. While the mouse moves the
bot runs every frame, so each frame's `turnPlayer` call adds its own `f32` increment. The duration
and shape are plausible choices, not fitted to recordings of people: no tape has a human hand on
the mouse.

## Known gaps

* Joining: a real client's frames are long and irregular while it builds the world; the pacer
  does not imitate that, so the first ticks after login come at a steadier pace than a real
  client's.
* The AFK frame rate reductions (non-default option) are not modelled.
* Frame start precision is 1 ms (epoll timeout); a `timerfd` would make it exact.
* Vanilla's two threads race: a netty-thread reply and a main-thread send produced within the same
  microseconds can leave in either order (the tapes' `wire-reorder` notes). In the driver the
  order is always "as handled", which is one of the orders vanilla produces.
