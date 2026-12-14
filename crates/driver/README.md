# golem-driver

Sockets, clocks and control for golem bots. The client crate (`crates/client`) is a state machine
with no I/O and no sense of time; this crate gives it both, for one bot or for thousands, and lets
programs and agents drive the bots.

```
 your program ──Rust API (Bot)──────────┐
 any language ──JSON lines (golem serve)┤
 a person ──────golem join──────────────┤
                                        ▼
        Runtime ── shard thread 0 ── epoll ── bot, bot, bot, ...
                ── shard thread 1 ── epoll ── bot, bot, ...        (one shard per core)
                ── blocking pool (HTTP, downloads)

        bot = TCP socket + Inbound/Outbound (framing, zlib, AES) + Client + tick timer + frame pacer
```

Two rules shape everything:

* **Bots are driven by input events only.** Keys go down and up, the mouse moves in whole counts,
  chat is submitted. There is no call that sets a position or a rotation. Every action takes the
  code path vanilla's keyboard and mouse handlers take, so what the server receives is what a
  vanilla client would send for those inputs.
* **Time is vanilla's.** Packets are handled and ticks run when a real client's frame loop would
  run them. [TIMING.md](TIMING.md) documents each modelled quantity, the vanilla code behind it
  and the measurements it rests on.

## Build and run

```sh
export PATH=~/.cargo/bin:$PATH
CARGO_TARGET_DIR=target-driver heavy cargo build --release -p golem-driver    # target-driver/release/golem
golem join 127.0.0.1:25565 --name Alice --version 26.2
golem serve --unix /tmp/golem.sock
golem bench 127.0.0.1:25565 --bots 500 --seconds 30 --view 8
```

Offline-mode servers work out of the box. Online-mode servers need an `Account` (a profile id
and a Minecraft access token, `BotConfig::account`); see "Requests from the client" below.

## `golem join`: one bot, interactively

Prints chat and events; reads commands from stdin:

| line | does |
|---|---|
| `hello there` | says it in chat |
| `/time set day` | runs a command |
| `.w 20` `.s 20` `.a 20` `.d 20` | holds a movement key for 20 ticks |
| `.sprint 40` `.sneak 20` `.jump` | forward+sprint, sneak, one jump |
| `.turn 300 -40` | moves the mouse by raw counts |
| `.look 90 0` | turns to yaw 90, pitch 0 with a mouse movement |
| `.goto 10.5 -3.5` | walks there in a straight line |
| `.state` `.ray` `.inv` `.ents` | prints state, the block under the crosshair, inventory, nearby entities |
| `{"op": ...}` | any protocol request (below) |
| `.quit` | disconnects |

Options: `--name`, `--version 26.1.2|26.2|26.3`, `--fps N|fast`, `--view N`, `--sensitivity S`.

## Rust API

```rust
use golem_driver::{Action, BotConfig, Condition, Runtime, RuntimeConfig, Version};
use std::time::Duration;

let rt = Runtime::new(RuntimeConfig::default())?;                 // one shard per core
let bot = rt.spawn(BotConfig::new("Alice", "127.0.0.1", 25565, Version::V26_2))?;
bot.wait(Condition::Spawned, Duration::from_secs(30))?;

// Raw input: the same events a tape records.
bot.key("key.forward", true);                                      // W down
bot.wait(Condition::Tick(bot.state()?.tick + 20), Duration::from_secs(5))?;
bot.key("key.forward", false);
bot.mouse_move(120.0, 0.0);                                        // 120 counts right = 18 degrees at default sensitivity

// Actions: small programs made of input events.
bot.run(Action::WalkTo { x: 10.5, z: -3.5, sprint: false, tolerance: 0.3 }, Duration::from_secs(30))??;
bot.run(Action::LookAt { x: 10.5, y: -59.0, z: 0.5 }, Duration::from_secs(5))??;
bot.act(Action::Hold { mapping: "key.sneak".into(), ticks: 10 })?;
bot.chat("hello");

// State.
let s = bot.state()?;                                              // position, rotation, health, food, game mode, ...
let below = bot.block_at(s.pos[0].floor() as i32, s.pos[1] as i32 - 1, s.pos[2].floor() as i32)?;
let hit = bot.raycast(4.5)?;                                       // block under the crosshair
let chat = bot.chat_since(0)?;
let ents = bot.entities()?;

// Anything else: run a closure on the bot's own thread with the whole BotCore
// (the Client, its Level, the simulated LocalPlayer).
let loaded = bot.with(|b| b.client.play.as_ref().map(|p| p.level.chunk_count()))?;

// Events from all bots.
let events = rt.subscribe(golem_driver::bot::EV_CHAT | golem_driver::bot::EV_LIFECYCLE);
```

* `Bot` is a cheap, clonable handle; every call hops to the bot's shard thread. `post` does not
  wait, `with` returns the closure's result, `wait` / `wait_then` wait for a `Condition`
  (`Spawned`, `OnGround`, `Tick(n)`, `ChatContains`, `ActionDone(id)`, `Idle`, `Near`,
  `Disconnected`, `Custom(closure)`), checked after every frame the bot runs.
* `BotConfig`: `view_distance`, `frame` (`FrameModel::limited(144)`, `::unlimited(300.0)`,
  `::fast()`; default: an ordinary frame rate picked from the seed), `seed`, `sensitivity`,
  `flush` (`PerPacket` as vanilla, or `PerBurst`), `chunk_cost`, `section_compile` (when `player_loaded` becomes possible; TIMING.md), `track_entities`,
  `reconnect_after_ms`, `brand`, `information`.
* `RuntimeConfig`: `shards` (0 = cores), `joins_per_second` (connection throttle over the whole
  runtime), `blocking_threads`, `pin`.
* `BotConfig` also has `account` (online mode, signed chat), `session` (the server-list choices:
  resource-pack policy incl. `ServerPackStatus::Ask`, LAN) and `handshake_host`.
* Blocking work: `ShardHandle::blocking(bot_id, work, done)` runs `work` on the worker pool and
  calls `done(&mut BotCore, &mut Cx, result)` back on the bot's shard.

### Requests from the client

The client crate never blocks; where vanilla hops to `Util.ioPool()` it emits a `NetEvent`, and
the driver (`src/requests.rs`, `BotCore::handle_net_events`) fulfils it:

| request | what the driver does |
|---|---|
| `JoinSession` | with an account: `POST session/minecraft/join` on the worker pool, answer with the result; without: "Invalid session" at once, as Mojang answers an offline launch |
| `EnableEncryption` | AES/CFB8 on both pipes, after the key packet has been written in plaintext |
| `PrepareKeyPair` | with an account: its `ProfileKeyPairManager` (cache, else `POST /player/certificates`), plus the services keys; without: no key |
| `DownloadResourcePacks` | HTTP GET with vanilla's `X-Minecraft-*` headers and `User-Agent`, 250 MB cap, SHA-1 check; results cached per process by (url, hash) |
| `ReloadResourcePacks` | answered "done" in the next frame |
| `Transfer` | the socket closes (event `transferring`), the new address is resolved on the pool, the same `Client` reconnects with `start_transfer` |

### Addresses (`src/resolve.rs`)

Exactly vanilla's `ConnectScreen.connect` path:

1. `ServerAddress.parseString` (Guava `HostAndPort`: `host`, `host:port`, `[v6]:port`; 25565 by
   default; anything unparsable is `server.invalid:25565`), `IDN.toASCII` for the host.
2. `InetAddress.getByName`: IPv4 first, as Java prefers.
3. Mojang's server blocklist (patchy's `BlockedServers`, fetched once per process from
   `sessionserver.mojang.com/blockedservers` like `MojangBlockListSupplier`; `RuntimeConfig::blocklist`
   / `--no-blocklist` turn it off): a blocked host or IP is "unknown host".
4. Port 25565 only: the `SRV` record `_minecraft._tcp.<host>`, asked of the system's DNS servers
   (or `RuntimeConfig::dns_servers` / `--dns`) as JNDI does: the first record in the answer wins
   (no priority/weight ordering), and its target keeps JNDI's trailing dot.
5. The handshake carries `getHostName()` and the port of what was connected to: after an SRV
   redirect `mc.example.com.` (with the dot) and the record's port; for an IP literal its
   forward-confirmed reverse-DNS name (`127.0.0.1` → `localhost`). Transfers go the same way.

`tests/address_golden.rs` compares parsing, IDN and the blocklist with the real Java classes
(`tools/address_golden.py`); `tools/srv_test.py` runs the whole path against a DNS stub and a fake
server that records the handshake. Not done: JNDI's TCP fallback for truncated answers.

`tools/requests_test.py` checks all of this against real servers: an
online-mode server refusing a bot without an account, the LAN path (key packet, encryption on,
the server's encrypted kick decoded), a required pack served locally (headers checked), a prompt
left open and answered, and a transfer.

### Actions (`golem_driver::Action`)

Run one after another per bot; `act` queues, `run` queues and waits, `cancel_actions` stops
everything and releases held keys.

| action | what the hands do |
|---|---|
| `Hold { mapping, ticks }`, `HoldMany { mappings, ticks }` | key(s) down, up after that many client ticks |
| `Jump` | space for two ticks |
| `Wait { ticks }` | nothing |
| `TurnBy { dx, dy }` | one hand movement of that many counts |
| `TurnTo { yaw, pitch }` | a hand movement to the nearest rotation a mouse can reach (0.15° steps at default sensitivity), the short way round |
| `LookAt { x, y, z }`, `LookAtEntity { id }` | the same, aimed at a point / an entity |
| `WalkTo { x, z, sprint, tolerance }` | turn, hold W, steer with small mouse corrections, release in time to stop on the spot; fails with `stuck ...` if it makes no progress for 3 s |
| `Chat(text)`, `Command(text)` | what the chat screen submits |
| `Input(event)` | any raw `InputEvent` |
| `Replay(replay)` | the inputs a real client consumed in a recorded session (a lab tape), tick by tick from the script's start; the tape's server console steps come out as `Event::ServerCommand` for the controller (`src/replay.rs`) |
| `ClickSlot { slot, button, shift }`, `ClickWidget { name, button }` | cursor onto a menu slot / a named widget of the open screen (positions from the client's inventory module: `slot_window_pos`, `widgets`), press, release next tick; `gui` on the wire lists the screen, slots with positions, widgets and the carried stack; `cursor` input moves the cursor, spawn `window: [w, h, guiScale]` sets the window |
| `Fuzz { seed, ticks, combat }` | seeded random play: movement keys, jump, sprint, sneak, optionally attack/use, hotbar keys and wheel, a damped random-walk mouse in whole counts |

Pathfinding, digging, placing, fighting and inventory handling are not here; they are meant to be
built the same way on top of `InputEvent` (`key.attack`, `key.use`, hotbar keys, GUI clicks).

## Wire protocol (`golem serve`)

Newline-delimited JSON over a Unix socket (`--unix PATH`) and/or TCP on a loopback address
(`--tcp 127.0.0.1:PORT`; other addresses are refused, there is no authentication). One request
per line; each gets exactly one response carrying its `id`. Events arrive in between as lines
with an `event` field.

Every bot request takes `bots`: a name, a list of names, `"*"` (default: all), or
`{"prefix": "b"}`. The response has one entry per bot (captured from a real session; long states cut with `...`):

```
→ {"id":1,"op":"spawn","name":"bot{}","count":3,"addr":"127.0.0.1:25681","version":"26.2","fps":144}
← {"id":1,"ok":true,"result":{"spawned":["bot0","bot1","bot2"]}}
→ {"id":2,"op":"wait","cond":{"type":"spawned"},"timeout_ms":30000}
← {"bots":{"bot0":{"met":true,"tick":5},"bot1":{"met":true,"tick":4},"bot2":{"met":true,"tick":4}},"id":2,"ok":true}
→ {"id":3,"op":"walk_to","bots":["bot0","bot1"],"x":10.5,"z":0.5,"wait":true}
← {"bots":{"bot0":{"action":1,"detail":"","ok":true,"state":{"chat_seq":2,"chunks":329,"dimension":"minecraft:overworld","entities":2,"food":20,"game_mode":"survival","health":20.0,"on_ground":true,"phase":"online","pos":[10.546...,-60.0,...],...}},"bot1":{...}},"id":3,"ok":true}
→ {"id":4,"op":"state","bots":"bot2"}
← {"bots":{"bot2":{"chat_seq":0,"chunks":329,"dimension":"minecraft:overworld","entities":2,"flying":false,"food":20,"game_mode":"survival","health":20.0,"held_slot":0,"in_world":true,"on_ground":true,"phase":"online","pitch":0.0,"pos":[7.5,-60.0,2.5],"saturation":5.0,"sneaking":false,"spawned":true,...}},"id":4,"ok":true}
```

A failed request answers `{"id":..,"ok":false,"error":"..."}`; a failure for one bot is
`{"error":"..."}` in that bot's entry.

| op | arguments | result |
|---|---|---|
| `hello` | | versions, shard count |
| `spawn` | `name` (`{}` = index), `count`, `first`, `addr` or `host`+`port`, `version`, `view_distance`, `fps` (number, `"fast"`, `"unlimited"`), `flush` (`packet`/`burst`), `chunk_cost` (`modelled`/`measured`), `section_compile` (`"measured"` default, a number of ms, or `"immediate"`: observable, tests and benchmarks only), `section_compile_floor_ms`, `sensitivity`, `seed`, `reconnect_ms`, `track_entities`, `brand`, `joins_per_second`, `accept_packs` (`true`/`false`: answer the pack prompt at once; `"ask"`: leave it open; `"enabled"`/`"disabled"`), `lan` | names |
| `pack_prompt` | optional `accept` (clicks Yes/No in the next frame) | `open`, `answered` |
| `list` | `bots` | phase, spawned, tick |
| `disconnect`, `reconnect`, `remove`, `cancel` | `bots` | |
| `input` | `events`: list of raw events (below) | count queued |
| `key` | `mapping`, `down` | |
| `mouse` | `dx`, `dy` raw counts, applied in the next frame's turn | |
| `hold` | `key` or `keys`, `ticks` | action id |
| `turn` | `dx`, `dy` counts as one hand movement | action id |
| `turn_to` | `yaw`, `pitch` | action id |
| `look_at` | `x`,`y`,`z` or `entity` | action id |
| `walk_to` | `x`, `z`, `sprint`, `tolerance` | action id |
| `jump`, `wait_ticks` (`ticks`), `chat` (`text`), `command` (`text`) | | action id |
| `act` | `actions`: list of `{"do": "<any action op>", ...}` run in order | last action id |
| `state` | | player state |
| `block` | `x`,`y`,`z` | name, state id, properties, loaded |
| `blocks` | `from`, `to` (`[x,y,z]`, at most 32768 blocks) | palette + indices in y,z,x order |
| `raycast` | `max` (default 4.5) | block, face, hit point, distance, or null |
| `entities` | `within` (blocks) | id, type, position, rotation, distance |
| `inventory` | | non-empty slots of the player inventory menu, held slot, open screen |
| `chat_log` | `after` (sequence number) | lines, `next` |
| `wait` | `cond`, `timeout_ms` | `met` / `timed_out` / `gone` |
| `subscribe` | `events`: `lifecycle`, `chat`, `health`, `screen`, `entities`, `actions`, `tick`, `all` (all but tick) | |
| `stats` | | totals: bots, CPU seconds, packets, late frames, RSS |

All action ops take `"wait": true` (answer when the action has finished, with its outcome and the
bot's state) and `timeout_ms`.

Raw input events (`input`):

```
{"type":"key","mapping":"key.forward","down":true}          default binding of a mapping (key or mouse button)
{"type":"raw_key","action":1,"key":87,"mods":0,"mappings":["key.forward"]}
{"type":"mouse_button","action":1,"button":0,"mods":0,"x":0,"y":0,"mappings":["key.attack"]}
{"type":"mouse_move","dx":12,"dy":-3}
{"type":"scroll","dx":0,"dy":-1}     {"type":"char","codepoint":97}     {"type":"focus","focused":false}
{"type":"chat","text":"hi"}          {"type":"command","text":"gamemode creative"}
{"type":"gui","name":"containerInput","ints":[0,36,0,0],"strs":["PICKUP"]}
```

Wait conditions: `{"type":"spawned"}`, `on_ground`, `tick` (`n`: absolute), `ticks` (`n`: from
now), `chat` (`contains`, optional `after`), `idle`, `near` (`x`,`z`,`radius`), `disconnected`.

Events: `connected`, `joined`, `spawned`, `disconnected` (`reason`), `transferring` (`host`, `port`), `chat` (`seq`, `kind`,
`sender`, `text`), `health`, `death`, `screen`, `entity_added`, `entity_removed`, `action_done`
(`action`, `ok`, `detail`), `tick`. Each has `bot`. A subscriber that falls 65536 events behind
loses events (counted in `stats.events_dropped`) rather than slowing the bots.

`tools/golemctl.py` is a 60-line Python client:

```python
from golemctl import Golem
g = Golem.launch()                                    # starts `golem serve` on a private socket
g.call("spawn", name="Alice", addr="127.0.0.1:25565", version="26.2")
g.one("wait", "Alice", cond={"type": "spawned"})
print(g.one("walk_to", "Alice", x=10.5, z=0.5, wait=True))
```

## How it runs many bots

* One shard per core: a thread with its own epoll instance (mio), its bots in a vector, and a
  binary heap of wake-up times. A bot never changes shard and shares no mutable state, so the hot
  path takes no locks. Other threads reach a shard through a channel plus an eventfd wake-up
  (one wake-up per burst of commands).
* A bot wakes about 20 times a second (its ticks), plus whenever its socket has data: frames in
  which nothing observable can happen are not run (TIMING.md).
* Game data (block states, shapes, registries) is parsed once per version and shared read-only.
* Reads go through one 256 kB buffer per shard; outbound packets through one reused scratch
  buffer per bot; a full socket queues bytes in order (4 MB cap, then the bot is dropped).
  A bot that would read more than 8 MB in one go yields to the others and continues afterwards.
* `joins_per_second` spaces out connects; `reconnect_after_ms` reconnects with a fresh client.
* Events and waits are callbacks on the shard thread; nothing a controller does can block a shard.

## Benchmarks

Measured 2026-11-10 against vanilla 26.2 servers (offline, peaceful, mobs off, compression 256).
CPU is the shard thread's own CPU time (`CLOCK_THREAD_CPUTIME_ID`) over the measurement window,
divided by bots and seconds; RSS is the golem process's growth per spawned bot. Bots join at 20/s,
are spread with `spreadplayers` (100 bots end up about 10 blocks apart: a crowd, every bot sees
the other 99), settle 25 s, then 30 s are measured. One shard.

**Idle crowd, 100 bots** (`tools/boat_maxbots.py --script bench.py ...` on a boat `large`
sandbox, 8 vCPU / 16 GB, server `-Xmx6g`):

| world | view distance | CPU ms per bot-second | RSS per bot | packets in per bot-second |
|---|---|---|---|---|
| flat | 2 | 0.74 | 1.5 MB | 3.6 |
| flat | 8 | 1.30 | 2.7 MB | 27 |
| flat | 12 | 1.11 | 4.0 MB | 36 |
| default | 2 | 0.88 | 2.4 MB | 10 |
| default | 8 | 1.48 | 8.7 MB | 69 |
| default | 12 | 1.09 | 15.8 MB | 133 |

The same matrix on the (shared, busy) development machine gave 0.91 to 1.69 ms and the same RSS.
Per-bot CPU here is dominated by the crowd: each bot ticks the 99 others it sees (entity
interpolation, pushing) and decodes their movement packets. RSS is dominated by chunks (about
3.7 kB per flat and 21 kB per default-world chunk, the same packed palettes vanilla keeps).

**Walking crowd** (everyone walks squares and jumps; dev machine): 3.4 ms per bot-second (flat,
vd 8) and 3.6 ms (default, vd 8), with 600 to 700 packets in per bot-second, i.e. the cost of
seeing 99 other moving players.

**Maximum bots on one core** (`tools/boat_maxbots.py --steps 400,700,1000,1300,1600 --view 2`:
boat `large` sandbox, golem pinned to CPU 0 with one shard, server pinned to CPUs 1-7 with
`-Xmx10g`, flat world, bots spread over 1600x1600 blocks so each sees a few neighbours, joining
at 25/s, 40 s settle, 30 s window):

| bots | CPU ms per bot-second | shard load | late frames | RSS per bot | join time |
|---|---|---|---|---|---|
| 400 | 0.27 | 10.7 % | 0.06 % | 2.9 MB | 16 s |
| 700 | 0.29 | 20.5 % | 0.02 % | 4.6 MB | 30 s |
| 1000 | 0.33 | 33.3 % | 0.01 % | 6.5 MB | 52 s |
| 1300 | 0.32 | 41.5 % | 0.01 % | 6.6 MB | 89 s |
| 1600 | none joined: the server collapsed | | | | 184 s |

All bots stayed connected and ticked at 20.00/s up to 1300; the vanilla server stopped answering
RCON from 700 players and could not take 1600. So one golem core sustained 1300 bots at 41 %
load, and the server, not golem, was the limit; at this per-bot cost one core would carry roughly
3000 such bots. RSS per bot grows with the number of players because every client keeps every
other player's tab-list entry (O(n²) in total: about 4 kB per entry per bot).

**What was optimised** (100-bot crowd, flat, vd 12; profile with `tools/bench.py --perf`):
1.86 → 1.26 ms per bot-second: cached hot entity data (health, sleeping position) and a
no-spectator shortcut in the entities module, a multiply instead of a divide in every block read
(`golem_world`), and skipping a remote entity's interpolation collision query when it cannot
change the result. Joining: libdeflate instead of zlib for inflating (inflate cycles 3.3x lower,
join-phase CPU -33 %). Memory: the deflater is created on the first compressed packet, inflate
buffers are trimmed, and (the chat agent's change) command trees are shared between connections:
one more flat-world connection now costs 0.97 MB instead of 1.62 MB (`examples/mem_profile.rs`).

## Anticheat (GrimAC)

Paper 26.2 build 135 + GrimAC 2.3.74 + packetevents 2.14.0, default Grim config with verbose
console output (every flag), offline, on boat `large` sandboxes. Flags come from Grim's console;
setbacks are `player_position` packets beyond the join and the scripts' own `tp` steps.
Measured 2026-11-11 (rounds three and four; earlier rounds in git history).

**Tick-exact replay.** `tools/grim/golemsync` is a small Paper plugin: it counts each player's
client ticks (`client_tick_end`) and runs a replayed script's console steps on the server tick
after the recorded client tick ends (what the lab's console fifo does for the real client); the
bot starts its synced replay (`Action::ReplaySynced`) at the first tick after the plugin's marker
and runs at 1 ms frames. Every run below is on a fresh server with a fresh player.

**Nine scripts, three runs each, side by side** (`tools/grim/compare_table.py`):

| script | real client (runs 1/2/3) | golem (runs 1/2/3) |
|---|---|---|
| walk-jump-sprint-sneak, fuzz-02, fuzz-03, swim, elytra-flight | none | none |
| fuzz-01 | – / Simulation 3 + Timer 1 + TimerLimit 1 / – | – / – / – |
| fuzz-04 | – / – / – | – / – / – |
| fuzz-05 | Simulation 1 (`.100803`), 1 setback, every run | the same, every run |
| obstacle-course | 23 + GroundSpoof / 5 / 5, 1 setback each | 5 / 5 / 13 + GroundSpoof, 1 setback each |
| at join (real client only) | Timer 6, TimerLimit 4 over 27 runs | – |

The obstacle-course flags are one event (powder snow with boots) with the same first five
offsets on both sides; the longer tail after it occurs on both sides. golem has no flag the real
client does not have. golem had extra position packets in 4 of 27 runs (2 each, no flag): one is a
fuzz-04 replay throwing an ender pearl the real client's runs never threw (the script drops and
re-collects items, whose server-side pickup is random); the other three (walk, swim, elytra in
one pass) are the join race explained under round four.

**Two bots on separate course copies** (the round-two anomaly): 3 unexpected teleports in 0.5
bot-hours instead of 922; the 922 were the two bots colliding while replaying the same course.

**Course soak, 30 bots each on its own copy, 40 min (20 bot-hours):** Simulation 55 = 11
obstacle-course runs x the real client's 5; nothing else; no kicks, warnings or disconnects.

**Collision pens, 40 bots fuzzing in 5x5 glass pens, 40 min (26.7 bot-hours):** Simulation 5,
no kicks. Unflagged position corrections about 4 per bot per 40 min.

**Real client crowded in, on the same busy server** (40 golem bots fuzzing in pens; the real
client in a 5x5 pen with 3 of them; 3 scripts x 3 runs): the real client got Timer 21,
TimerLimit 18, Simulation 34, AirLiquidBreak 1 and 6 unexplained position packets; its three
golem pen-mates got Simulation 8 and 1 position packet in 27 bot-recordings. The golem bots in
the far pens got ~3.2 unflagged position packets per recording. A plugin logging every Bukkit
teleport saw only the 360 command teleports: those packets are not server teleports but written
straight to the connection (as an anticheat's packet-level setback is), and they hit bots moved to
distant pens on a busy server, not the ones that stayed near spawn.

**Round four: the unflagged position packets.** Server side, `tools/grim/golemsync` now logs
every outbound `player_position` with its teleport id, writer stack and chunk sends in the 3 s
before, and the driver writes a per-frame packet trace (`GOLEM_TRACE_DIR`, `GOLEM_TRACE_BOTS`).
Neither those logs nor Bukkit's teleport events see the extra packets. Their teleport ids are
random 32-bit numbers, and Grim's `SetbackTeleportUtil.sendSetback` (GrimAC 2.3.74 bytecode)
draws its id from `Random.nextInt()` and sends through its own shaded packetevents with
`sendPacketSilently`. The path is `MovementCheckRunner.processAndCheckMovementPacket`. A
movement packet arrives while `insideUnloadedChunk()` is true, meaning the client has not yet
answered the transaction Grim sent after the chunk it stands in. Grim then calls
`executeNonSimulatingForceResync`, a setback to the last good position. It is a resync, not a
check: nothing is flagged.

- *Far pen, busy server* (`farpen.jsonl`, 3 runs; `loader.py` with `LOAD_REAL_PEN=1`). The real
  client is teleported into a far pen with 3 golem bots, and 36 bots fuzz in the neighbouring
  pens. The real client got 3, 3 and 3 such packets within 0.2 s of its teleport, all at the
  teleport's destination. The 120 golem bot-runs got 2 to 5 each (mean 2.65), all within 1.2 s
  of their own pen teleport. Neither side got any for the rest of the 2-minute fuzz. So this is
  the same rate, caused by the teleport and the chunk loading it starts. Round three's "~3 per
  bot per recording" was exactly this burst, and the bots near spawn never teleported far. All
  3 far-pen tapes pass `golem-verify` byte for byte.
- *The pairs in synced replays* (walk, swim, elytra, 10 runs each side, fresh server per run).
  The real client got 0 of 30, and golem got a pair in 8 of 30. In every golem run with a
  pair, no Grim ping arrived between the first chunk and golem's `player_loaded`, and golem
  sent `player_loaded` 33 to 44 ms after that chunk. In every run without a pair, at least one
  ping was answered first. The real client always took 210 to 1713 ms, with 5 to 37 pings in
  between (`tools/grim/r4_loaded.py`). The cause is golem's `player_loaded` model (TIMING.md):
  3 to 5 frames plus a 35 ms median compile. The synced replays run at 1 ms frames, which
  makes that faster than any recorded lab client (min 288 ms on the 38 tapes, 210 ms here).
  Packet contents are identical; only this join timing differed, and it drew an unflagged
  setback pair from Grim. **Fixed:** the model is now time-based (TIMING.md, "player_loaded").
  The delay is drawn from the measured real-client distribution (354 joins on all three
  versions: log-normal, median 610 ms, sigma 0.652, floor 138 ms), seeded per bot, and the same
  at any frame rate. Rerun with the fix, 10 runs each of walk, swim and elytra on fresh servers:
  golem got a pair in 0 of 30 runs, the same as the real client. Golem's `player_loaded` came
  831 to 878 ms after the chunk, after 14 to 24 Grim pings. Every run's bot is named `golem`, so
  every run drew the same delay.

**Verdict.** With replay artefacts removed (tick-exact replays, fresh players, bots apart), no
Grim check fires for golem that does not fire for the real client. Every golem flag has the same
check and offsets as a real-client flag at the same moment, and in the crowded pen the real
client was flagged far more than golem. Every unflagged position packet is now explained. After
a far teleport on a busy server, Grim's unloaded-chunk resync hits the real client and golem at
the same rate. The only golem-only effect is a pair of those resyncs at join, when a bot at 1 ms
frames left the loading screen 33 to 81 ms after its first chunk, faster than the lab's
software-rendered client ever did. With the time-based model, that pair is gone (0 of 30).

**Observable: `section_compile: "immediate"`.** That spawn option, for tests and benchmarks,
reports the player's section compiled in the first frame that has the chunk. A server can see
it: `player_loaded` 1 to 2 ticks after the chunk, faster than any recorded client, and GrimAC
answers the bot's first moves with resyncs whenever it beats Grim's transaction for the chunk.
The default (`measured`) and fixed delays (`section_compile: <ms>`, with
`section_compile_floor_ms` to change the floor) do not have this problem.

**Player pushing** (client-simulated; no tape had a second player before): the real client was
recorded while two golem bots walked into it, stood while it walked into them, and pushed it while
it sneaked, on flat ground, in water, on ice and off a 3-high ledge, on 26.1.2, 26.2 and 26.3
(`tools/push/`, `lab/tapes/<v>/push-*.tape`); it moved without input of its own on 68-191 ticks
per tape. All 12 tapes pass `golem-verify` byte for byte.

## Tests and tools

| | |
|---|---|
| `heavy cargo test -p golem-driver` | timer, tick rate, pacer, mouse planning; `tests/address_golden.rs`; `tests/session.rs`: a bot over a Unix socket pair against a scripted server replaying a real session (login, configuration, play, transfer, play again), no network |
| `python3 tools/live_test.py [versions]` | starts a vanilla server (offline, 1 GB), joins, walks 10 blocks, sprint-jumps, sneaks, chats, and checks the **server's** view: position over RCON, no "moved wrongly"/"moved too quickly"/kick in its log |
| `python3 tools/compression_check.py` | `golem::net::Outbound` against the JDK's `Deflater` driven exactly like `CompressionEncoder`, byte for byte |
| `python3 tools/measure_tapes.py lab/tapes/26.2/*.tape` | the measurements TIMING.md quotes |
| `python3 tools/requests_test.py [versions]` | the client's driver requests against real servers (see above) |
| `python3 tools/bench.py ...` | load benchmark against a fresh local server per configuration (see Benchmarks) |
| `python3 tools/boat_maxbots.py --steps ...` | the max-bots-per-core ramp (`tools/maxbots.py`) on a throwaway boat sandbox, deleted afterwards |
| `cargo run --release -p golem-driver --example mem_profile -- TAPE` | where one connection's memory goes, by packet type (counting allocator, tape replay) |
| `python3 tools/srv_test.py` | SRV redirect and handshake host/port against a DNS stub |
| `python3 tools/grim/boat_grim2.py --out DIR [--phases vanilla,golem,two,soak,load]` | round-three GrimAC runs on a boat sandbox (results fetched after every phase); `tools/grim/compare_table.py DIR` |
| `python3 tools/push/boat_push.py --out DIR` | the real client recorded while golem bots push it (then `golem-verify` the tapes) |
| `heavy python3 tools/grim/local_grim.py --tapes ... [--world-cmds common,course] [--fps fast]` | Paper + Grim locally (-Xmx1g, needs `target-driver/live/paper-base` with paper.jar and plugins/), every teleport and flag with the bot's context |
| `tools/mcserver.py`, `tools/golemctl.py` | throwaway server and protocol client used by the above |

On the development machine every one of these goes through the job queue as a whole:
`heavy python3 crates/driver/tools/live_test.py` (the server and golem it starts then run inside
that job).

## Gaps

See the end of TIMING.md for timing. Besides:

* A real online-mode login has never been run (no account was available): the session join and
  key fetch are the auth crate's golden-tested requests, and the local test stops where the server
  rejects the session. Accounts are a Rust API only; the wire protocol cannot pass a token.
* Resource-pack reload is answered in the next frame; a real client's reload takes many frames.
* The only screen the driver manages is the level loading screen. Death screen, containers and
  chat screen state come from the client crate as its subsystems land.
* Chat lines, entities, health and inventory in queries come from the driver's own observer
  (`src/observe.rs`), a plain reading of the packets, not from the client's subsystems.
* `WalkTo` is a straight line with no obstacle handling. No pathfinding.
