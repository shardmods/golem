//! The wire protocol: newline-delimited JSON over a Unix socket or localhost TCP.
//!
//! One request per line, one response per request (matched by `id`), events as they happen.
//! A request addresses any number of bots through `bots`. README.md lists every operation.

use crate::actions::Action;
use crate::bot::{self, BotConfig, BotCore, BotId, ChunkCost, Condition, Event, FlushMode, SectionCompile, WaitResult};
use crate::query::{BlockInfo, PlayerState};
use crate::runtime::{Bot, Runtime};
use crate::timing::FrameModel;
use golem_client::input::InputEvent;
use golem_proto::Version;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Serve on a Unix socket (the file is replaced if it exists). Blocks.
pub fn serve_unix(rt: Arc<Runtime>, path: &str) -> std::io::Result<()> {
    let _ = std::fs::remove_file(path);
    let l = std::os::unix::net::UnixListener::bind(path)?;
    for s in l.incoming() {
        let s = s?;
        let w = s.try_clone()?;
        spawn_conn(rt.clone(), Box::new(s), Box::new(w));
    }
    Ok(())
}

/// Serve on TCP. Refuses anything but a loopback address: the protocol has no authentication.
pub fn serve_tcp(rt: Arc<Runtime>, addr: &str) -> std::io::Result<()> {
    let l = std::net::TcpListener::bind(addr)?;
    if !l.local_addr()?.ip().is_loopback() {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "golem serve only listens on loopback addresses"));
    }
    for s in l.incoming() {
        let s = s?;
        s.set_nodelay(true).ok();
        let w = s.try_clone()?;
        spawn_conn(rt.clone(), Box::new(s), Box::new(w));
    }
    Ok(())
}

fn spawn_conn(rt: Arc<Runtime>, r: Box<dyn Read + Send>, mut w: Box<dyn Write + Send>) {
    let (out, rx) = channel::<String>();
    std::thread::spawn(move || {
        while let Ok(mut line) = rx.recv() {
            line.push('\n');
            // Batch whatever else is already queued into one write.
            while let Ok(more) = rx.try_recv() {
                line.push_str(&more);
                line.push('\n');
            }
            if w.write_all(line.as_bytes()).is_err() || w.flush().is_err() {
                return;
            }
        }
    });
    std::thread::spawn(move || {
        let mut conn = Conn { rt, out };
        for line in BufReader::new(r).lines() {
            let Ok(line) = line else { break };
            if line.trim().is_empty() {
                continue;
            }
            conn.handle_line(&line);
        }
    });
}

/// Handle requests from any line source, writing responses and events to `out`. Used by the
/// socket servers above and by `golem join`'s stdin.
pub struct Conn {
    pub rt: Arc<Runtime>,
    pub out: Sender<String>,
}

/// Collects one result per addressed bot, then answers once.
struct Agg {
    id: Value,
    left: usize,
    results: Map<String, Value>,
    out: Sender<String>,
}

type AggRef = Arc<Mutex<Agg>>;

fn agg_put(agg: &AggRef, name: &str, v: Value) {
    let mut a = agg.lock().unwrap();
    a.results.insert(name.to_owned(), v);
    a.left -= 1;
    if a.left == 0 {
        let line = json!({"id": a.id, "ok": true, "bots": std::mem::take(&mut a.results)}).to_string();
        let _ = a.out.send(line);
    }
}

fn err(msg: impl Into<String>) -> Value {
    json!({"error": msg.into()})
}

fn f(v: &Value, k: &str) -> Option<f64> {
    v.get(k).and_then(|x| x.as_f64())
}
fn i(v: &Value, k: &str) -> Option<i64> {
    v.get(k).and_then(|x| x.as_i64())
}
fn s<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k).and_then(|x| x.as_str())
}
fn b(v: &Value, k: &str) -> Option<bool> {
    v.get(k).and_then(|x| x.as_bool())
}
fn strs(v: &Value, k: &str) -> Vec<String> {
    v.get(k).and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_owned())).collect()).unwrap_or_default()
}

pub fn state_json(p: &PlayerState) -> Value {
    let game_mode = ["survival", "creative", "adventure", "spectator"].get(p.game_mode as usize).copied().unwrap_or("?");
    json!({
        "phase": p.phase, "spawned": p.spawned, "tick": p.tick, "in_world": p.in_world,
        "pos": p.pos, "vel": p.vel, "yaw": p.yaw, "pitch": p.pitch,
        "on_ground": p.on_ground, "horizontal_collision": p.horizontal_collision, "in_water": p.in_water,
        "sneaking": p.sneaking, "sprinting": p.sprinting, "flying": p.flying,
        "health": p.health, "food": p.food, "saturation": p.saturation, "xp_level": p.xp_level,
        "game_mode": game_mode,
        "dimension": p.dimension, "held_slot": p.held_slot, "chunks": p.chunks, "entities": p.entities,
        "chat_seq": p.chat_seq, "teleports": p.teleports, "pending_actions": p.pending_actions, "disconnect_reason": p.disconnect_reason,
    })
}

fn block_json(bi: &BlockInfo) -> Value {
    let props: Map<String, Value> = bi.props.iter().map(|(k, v)| (k.to_string(), Value::from(*v))).collect();
    json!({"name": bi.name, "state": bi.state, "props": props, "loaded": bi.loaded})
}

pub fn event_json(name: &str, ev: &Event) -> Value {
    match ev {
        Event::Connected => json!({"event": "connected", "bot": name}),
        Event::Joined => json!({"event": "joined", "bot": name}),
        Event::Spawned => json!({"event": "spawned", "bot": name}),
        Event::Disconnected { reason } => json!({"event": "disconnected", "bot": name, "reason": reason}),
        Event::Transferring { host, port } => json!({"event": "transferring", "bot": name, "host": host, "port": port}),
        Event::Chat(l) => json!({"event": "chat", "bot": name, "seq": l.seq, "kind": l.kind.name(), "sender": l.sender, "text": l.text}),
        Event::Health { health, food } => json!({"event": "health", "bot": name, "health": health, "food": food}),
        Event::Death { message } => json!({"event": "death", "bot": name, "message": message}),
        Event::Screen(Some(sc)) => json!({"event": "screen", "bot": name, "container": sc.container_id, "kind": sc.kind, "title": sc.title}),
        Event::Screen(None) => json!({"event": "screen", "bot": name, "container": Value::Null}),
        Event::EntityAdded(id) => json!({"event": "entity_added", "bot": name, "entity": id}),
        Event::EntityRemoved(id) => json!({"event": "entity_removed", "bot": name, "entity": id}),
        Event::ActionDone { id, ok, detail } => json!({"event": "action_done", "bot": name, "action": id, "ok": ok, "detail": detail}),
        Event::ServerCommand { command, recorded_player } => json!({"event": "server_command", "bot": name, "command": command, "recorded_player": recorded_player}),
        Event::Tick(n) => json!({"event": "tick", "bot": name, "tick": n}),
    }
}

fn event_mask(names: &[String]) -> u32 {
    let mut m = 0;
    for n in names {
        m |= match n.as_str() {
            "lifecycle" => bot::EV_LIFECYCLE,
            "chat" => bot::EV_CHAT,
            "health" => bot::EV_HEALTH,
            "screen" => bot::EV_SCREEN,
            "entities" => bot::EV_ENTITIES,
            "actions" => bot::EV_ACTIONS,
            "tick" => bot::EV_TICK,
            "all" => bot::EV_ALL_BUT_TICK,
            _ => 0,
        };
    }
    m
}

/// One input event from JSON. `turn` is not here: mouse movement goes through `mouse_move`.
fn parse_input(v: Version, e: &Value) -> Result<InputEvent, String> {
    let t = s(e, "type").ok_or("event needs a type")?;
    Ok(match t {
        "key" => crate::keys::key_event(v, s(e, "mapping").ok_or("key needs mapping")?, b(e, "down").unwrap_or(true)),
        "raw_key" => InputEvent::Key { action: i(e, "action").unwrap_or(1) as u8, key: i(e, "key").unwrap_or(-1) as i32, mods: i(e, "mods").unwrap_or(0) as u32, mappings: strs(e, "mappings") },
        "mouse_button" => InputEvent::MouseButton {
            action: i(e, "action").unwrap_or(1) as u8,
            button: i(e, "button").unwrap_or(0) as u32,
            mods: i(e, "mods").unwrap_or(0) as u32,
            x: f(e, "x").unwrap_or(0.0),
            y: f(e, "y").unwrap_or(0.0),
            mappings: strs(e, "mappings"),
        },
        // Cursor position in window coordinates (screens hover, drag and click by it).
        "cursor" => InputEvent::MouseMove { x: f(e, "x").ok_or("cursor needs x")?, y: f(e, "y").ok_or("cursor needs y")? },
        "char" => InputEvent::Char { codepoint: i(e, "codepoint").ok_or("char needs codepoint")? as u32 },
        "scroll" => InputEvent::Scroll { dx: f(e, "dx").unwrap_or(0.0), dy: f(e, "dy").unwrap_or(0.0) },
        "focus" => InputEvent::Focus { focused: b(e, "focused").unwrap_or(true) },
        "chat" => InputEvent::Chat(s(e, "text").ok_or("chat needs text")?.to_owned()),
        "command" => InputEvent::Command(s(e, "text").ok_or("command needs text")?.trim_start_matches('/').to_owned()),
        "gui" => InputEvent::Gui {
            name: s(e, "name").ok_or("gui needs name")?.to_owned(),
            ints: e.get("ints").and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|x| x.as_i64()).collect()).unwrap_or_default(),
            strs: strs(e, "strs"),
        },
        other => return Err(format!("unknown input type {other}")),
    })
}

/// An action from JSON (`{"do": "walk_to", ...}`), or from a request whose `op` is the action.
fn parse_action(e: &Value, kind: &str) -> Result<Action, String> {
    Ok(match kind {
        "hold" => {
            let ticks = i(e, "ticks").ok_or("hold needs ticks")? as u32;
            match s(e, "key") {
                Some(k) => Action::Hold { mapping: k.to_owned(), ticks },
                None => {
                    let keys = strs(e, "keys");
                    if keys.is_empty() {
                        return Err("hold needs key or keys".into());
                    }
                    Action::HoldMany { mappings: keys, ticks }
                }
            }
        }
        "wait_ticks" => Action::Wait { ticks: i(e, "ticks").ok_or("wait_ticks needs ticks")? as u32 },
        "turn" => Action::TurnBy { dx: f(e, "dx").unwrap_or(0.0).round() as i64, dy: f(e, "dy").unwrap_or(0.0).round() as i64 },
        "turn_to" => Action::TurnTo { yaw: f(e, "yaw").ok_or("turn_to needs yaw")? as f32, pitch: f(e, "pitch").unwrap_or(0.0) as f32 },
        "look_at" => match i(e, "entity") {
            Some(id) => Action::LookAtEntity { id: id as i32 },
            None => Action::LookAt { x: f(e, "x").ok_or("look_at needs x,y,z or entity")?, y: f(e, "y").ok_or("look_at needs y")?, z: f(e, "z").ok_or("look_at needs z")? },
        },
        "walk_to" => Action::WalkTo { x: f(e, "x").ok_or("walk_to needs x")?, z: f(e, "z").ok_or("walk_to needs z")?, sprint: b(e, "sprint").unwrap_or(false), tolerance: f(e, "tolerance").unwrap_or(0.3) },
        "jump" => Action::Jump,
        "replay" => {
            let r = load_replay(s(e, "tape").ok_or("replay needs tape (a path on this machine)")?)?;
            match s(e, "sync") {
                Some(marker) => Action::ReplaySynced { replay: r, marker: marker.to_owned() },
                None => Action::Replay(r),
            }
        }
        "fuzz" => Action::Fuzz { seed: i(e, "seed").unwrap_or(0) as u64, ticks: i(e, "ticks").unwrap_or(1200) as u32, combat: b(e, "combat").unwrap_or(false) },
        "click_widget" => Action::ClickWidget { name: s(e, "name").ok_or("click_widget needs name")?.to_owned(), button: i(e, "button").unwrap_or(0) as usize },
        "click_slot" => Action::ClickSlot { slot: i(e, "slot").ok_or("click_slot needs slot")? as usize, button: i(e, "button").unwrap_or(0) as usize, shift: b(e, "shift").unwrap_or(false) },
        "chat" => Action::Chat(s(e, "text").ok_or("chat needs text")?.to_owned()),
        "command" => Action::Command(s(e, "text").ok_or("command needs text")?.trim_start_matches('/').to_owned()),
        other => return Err(format!("unknown action {other}")),
    })
}

/// Tapes are parsed once per path and shared by every bot that replays them.
fn load_replay(path: &str) -> Result<crate::replay::Replay, String> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<HashMap<String, crate::replay::Replay>>> = OnceLock::new();
    let mut c = CACHE.get_or_init(Default::default).lock().unwrap();
    if let Some(r) = c.get(path) {
        return Ok(r.clone());
    }
    let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    let r = crate::replay::Replay(Arc::new(crate::replay::ReplayScript::from_tape(&bytes).map_err(|e| format!("{path}: {e}"))?));
    c.insert(path.to_owned(), r.clone());
    Ok(r)
}

fn parse_cond(c: &Value, b: &BotCore) -> Result<Condition, String> {
    Ok(match s(c, "type").ok_or("cond needs a type")? {
        "spawned" => Condition::Spawned,
        "on_ground" => Condition::OnGround,
        "tick" => Condition::Tick(i(c, "n").ok_or("tick needs n")? as u64),
        "ticks" => Condition::Tick(b.ticks + i(c, "n").ok_or("ticks needs n")? as u64),
        "chat" => Condition::ChatContains { text: s(c, "contains").ok_or("chat needs contains")?.to_owned(), after: i(c, "after").map(|x| x as u64).unwrap_or(b.obs.chat_seq) },
        "idle" => Condition::Idle,
        "disconnected" => Condition::Disconnected,
        "near" => Condition::Near { x: f(c, "x").ok_or("near needs x")?, z: f(c, "z").ok_or("near needs z")?, radius: f(c, "radius").unwrap_or(0.5) },
        other => return Err(format!("unknown condition {other}")),
    })
}

fn wait_json(r: &WaitResult) -> Value {
    match r {
        WaitResult::Met => json!({"met": true}),
        WaitResult::TimedOut => json!({"met": false, "timed_out": true}),
        WaitResult::Gone(why) => json!({"met": false, "gone": why}),
    }
}

fn parse_version(v: &Value) -> Result<Version, String> {
    let name = s(v, "version").unwrap_or("26.2");
    Version::parse(name).ok_or_else(|| format!("unknown version {name}"))
}

/// Build bot configs from a `spawn` request.
pub fn parse_spawn(v: &Value) -> Result<Vec<BotConfig>, String> {
    let version = parse_version(v)?;
    let (host, port) = match s(v, "addr") {
        Some(a) => {
            // ServerAddress.parseString: "host", "host:port", "[v6]:port"; port 25565 by default.
            let sa = crate::resolve::ServerAddress::parse(a);
            (sa.host, sa.port)
        }
        None => (s(v, "host").unwrap_or("127.0.0.1").to_owned(), i(v, "port").unwrap_or(25565) as u16),
    };
    let name = s(v, "name").ok_or("spawn needs name")?;
    let count = i(v, "count").unwrap_or(1).max(1) as usize;
    let first = i(v, "first").unwrap_or(0) as usize;
    let mut out = Vec::with_capacity(count);
    for k in 0..count {
        let n = if name.contains("{}") { name.replace("{}", &(first + k).to_string()) } else if count > 1 { format!("{name}{}", first + k) } else { name.to_owned() };
        if n.is_empty() || n.len() > 16 {
            return Err(format!("player name {n:?} must be 1 to 16 characters"));
        }
        let mut c = BotConfig::new(&n, &host, port, version);
        if let Some(x) = i(v, "view_distance") {
            c.view_distance = x.clamp(2, 32) as u8;
        }
        match v.get("fps") {
            Some(Value::String(m)) if m == "fast" => c.frame = Some(FrameModel::fast()),
            Some(Value::String(m)) if m == "unlimited" => c.frame = Some(FrameModel::unlimited(f(v, "mean_fps").unwrap_or(300.0))),
            Some(x) if x.is_number() => c.frame = Some(FrameModel::limited(x.as_f64().unwrap_or(60.0).clamp(1.0, 1000.0) as u32)),
            _ => {}
        }
        match s(v, "flush") {
            Some("burst") => c.flush = FlushMode::PerBurst,
            Some("packet") | None => {}
            Some(o) => return Err(format!("flush must be packet or burst, not {o}")),
        }
        match s(v, "chunk_cost") {
            Some("measured") => c.chunk_cost = ChunkCost::Measured,
            Some("modelled") | None => {}
            Some(o) => return Err(format!("chunk_cost must be modelled or measured, not {o}")),
        }
        // When `player_loaded` becomes possible (TIMING.md): measured (default), a fixed delay, or
        // immediate (tests and benchmarks; observable by the server).
        let floor = i(v, "section_compile_floor_ms").map(|x| x.clamp(0, 60_000) as u32);
        match v.get("section_compile") {
            Some(Value::String(m)) if m == "immediate" => c.section_compile = SectionCompile::Immediate,
            Some(Value::String(m)) if m == "measured" => {}
            None => {}
            Some(x) if x.is_number() => c.section_compile = SectionCompile::Fixed { ms: x.as_f64().unwrap_or(0.0).clamp(0.0, 60_000.0) as u32 },
            Some(o) => return Err(format!("section_compile must be measured, immediate or milliseconds, not {o}")),
        }
        if let (Some(floor_ms), SectionCompile::Measured { .. }) = (floor, c.section_compile) {
            c.section_compile = SectionCompile::Measured { floor_ms };
        }
        if let Some(x) = f(v, "sensitivity") {
            c.sensitivity = x.clamp(0.0, 1.0);
        }
        if let Some(x) = i(v, "seed") {
            c.seed = (x as u64).wrapping_add(k as u64);
        }
        if let Some(x) = i(v, "reconnect_ms") {
            c.reconnect_after_ms = Some(x.max(0) as u64);
        }
        if let Some(x) = b(v, "lan") {
            c.session.get_or_insert_with(Default::default).lan = x;
        }
        {
            use golem_client::session::ServerPackStatus;
            // true / false: answer the prompt at once; "ask": leave it open for `pack_prompt`;
            // "enabled" / "disabled": the server list entry's setting (no prompt).
            let st = match v.get("accept_packs") {
                Some(Value::Bool(x)) => Some(ServerPackStatus::Prompt { accept: *x }),
                Some(Value::String(x)) if x == "ask" => Some(ServerPackStatus::Ask),
                Some(Value::String(x)) if x == "enabled" => Some(ServerPackStatus::Enabled),
                Some(Value::String(x)) if x == "disabled" => Some(ServerPackStatus::Disabled),
                Some(o) => return Err(format!("accept_packs must be true, false, \"ask\", \"enabled\" or \"disabled\", not {o}")),
                None => None,
            };
            if let Some(st) = st {
                c.session.get_or_insert_with(Default::default).server_packs = st;
            }
        }
        if let Some(w) = v.get("window").and_then(|w| w.as_array()) {
            let n = |k: usize, d: i64| w.get(k).and_then(|x| x.as_i64()).unwrap_or(d) as i32;
            c.window = Some((n(0, 640), n(1, 480), n(2, 2)));
        }
        if let Some(x) = b(v, "track_entities") {
            c.track_entities = x;
        }
        if let Some(x) = s(v, "brand") {
            c.brand = x.to_owned();
        }
        out.push(c);
    }
    Ok(out)
}

impl Conn {
    fn reply(&self, id: &Value, result: Value) {
        let _ = self.out.send(json!({"id": id, "ok": true, "result": result}).to_string());
    }
    fn fail(&self, id: &Value, msg: impl Into<String>) {
        let _ = self.out.send(json!({"id": id, "ok": false, "error": msg.into()}).to_string());
    }

    /// `bots`: "*" (or absent) = all, a name, a list of names, or {"prefix": "..."}.
    fn select(&self, v: &Value) -> Result<Vec<(String, Bot)>, String> {
        match v.get("bots").or_else(|| v.get("bot")) {
            None => Ok(self.rt.bots()),
            Some(Value::String(n)) if n == "*" => Ok(self.rt.bots()),
            Some(Value::String(n)) => self.rt.bot(n).map(|bt| vec![(n.clone(), bt)]).ok_or_else(|| format!("no bot named {n}")),
            Some(Value::Array(a)) => a
                .iter()
                .map(|n| {
                    let n = n.as_str().ok_or("bot names must be strings")?;
                    self.rt.bot(n).map(|bt| (n.to_owned(), bt)).ok_or_else(|| format!("no bot named {n}"))
                })
                .collect(),
            Some(Value::Object(o)) => {
                let p = o.get("prefix").and_then(|x| x.as_str()).ok_or("selector object needs prefix")?;
                Ok(self.rt.bots().into_iter().filter(|(n, _)| n.starts_with(p)).collect())
            }
            _ => Err("bad bots selector".into()),
        }
    }

    /// Run `f` on every selected bot; its return value (or a deferred answer through the
    /// `Reply`) becomes that bot's entry in the response.
    fn each(&self, id: &Value, v: &Value, f: impl Fn(&mut BotCore, u64, Reply) + Send + Sync + 'static) {
        let bots = match self.select(v) {
            Ok(bots) => bots,
            Err(e) => return self.fail(id, e),
        };
        if bots.is_empty() {
            let _ = self.out.send(json!({"id": id, "ok": true, "bots": {}}).to_string());
            return;
        }
        let agg = Arc::new(Mutex::new(Agg { id: id.clone(), left: bots.len(), results: Map::new(), out: self.out.clone() }));
        let f = Arc::new(f);
        for (name, bt) in bots {
            let (agg2, f2, name2) = (agg.clone(), f.clone(), name.clone());
            let sent = bt.try_post(move |core, now| match core {
                Some(core) => f2(core, now, Reply { agg: agg2, name: name2, done: false }),
                None => agg_put(&agg2, &name2, err("bot is gone")),
            });
            if !sent {
                agg_put(&agg, &name, err("runtime stopped"));
            }
        }
    }

    pub fn handle_line(&mut self, line: &str) {
        let v: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(e) => return self.fail(&Value::Null, format!("bad JSON: {e}")),
        };
        let id = v.get("id").cloned().unwrap_or(Value::Null);
        let Some(op) = s(&v, "op").map(|x| x.to_owned()) else { return self.fail(&id, "request needs op") };
        match op.as_str() {
            "hello" => self.reply(&id, json!({"golem": env!("CARGO_PKG_VERSION"), "versions": ["26.1.2", "26.2", "26.3"], "shards": self.rt.shard_count()})),
            // A tape's console steps with the script tick they ran before (for GolemSync).
            "replay_steps" => match s(&v, "tape").ok_or_else(|| "replay_steps needs tape".to_owned()).and_then(load_replay) {
                Err(e) => self.fail(&id, e),
                Ok(r) => {
                    let steps: Vec<Value> = r
                        .0
                        .steps
                        .iter()
                        .filter_map(|(t, st)| match st {
                            crate::replay::ReplayStep::Server(c) => Some(json!([t, c])),
                            _ => None,
                        })
                        .collect();
                    self.reply(&id, json!({"player": r.0.player, "ticks": r.0.ticks, "server_steps": steps}))
                }
            },
            "spawn" => match parse_spawn(&v) {
                Err(e) => self.fail(&id, e),
                Ok(cfgs) => {
                    if let Some(r) = f(&v, "joins_per_second") {
                        self.rt.set_joins_per_second(r);
                    }
                    let mut names = Vec::new();
                    for c in cfgs {
                        let n = c.name.clone();
                        match self.rt.spawn(c) {
                            Ok(_) => names.push(n),
                            Err(e) => return self.fail(&id, format!("{n}: {e} (spawned so far: {names:?})")),
                        }
                    }
                    self.reply(&id, json!({"spawned": names}));
                }
            },
            "list" => self.each(&id, &v, |c, _, r| r.put(json!({"phase": c.phase.name(), "spawned": c.spawned(), "tick": c.ticks}))),
            "remove" => match self.select(&v) {
                Err(e) => self.fail(&id, e),
                Ok(bots) => {
                    let names: Vec<String> = bots.iter().map(|x| x.0.clone()).collect();
                    for (_, bt) in &bots {
                        self.rt.remove(bt);
                    }
                    self.reply(&id, json!({"removed": names}));
                }
            },
            "disconnect" | "reconnect" | "cancel" => match self.select(&v) {
                Err(e) => self.fail(&id, e),
                Ok(bots) => {
                    for (_, bt) in &bots {
                        match op.as_str() {
                            "disconnect" => bt.disconnect(),
                            "reconnect" => bt.reconnect(),
                            _ => bt.cancel_actions(),
                        }
                    }
                    self.reply(&id, json!({"bots": bots.len()}));
                }
            },
            "input" => {
                let events = v.get("events").and_then(|x| x.as_array()).cloned().unwrap_or_default();
                self.each(&id, &v, move |c, _, r| {
                    let mut n = 0;
                    for e in &events {
                        // Raw mouse movement is not an event of its own: it accumulates until
                        // the frame's turn, as `MouseHandler.onMove` does.
                        if s(e, "type") == Some("mouse_move") || s(e, "type") == Some("turn") {
                            c.mouse_move(f(e, "dx").unwrap_or(0.0), f(e, "dy").unwrap_or(0.0));
                            n += 1;
                            continue;
                        }
                        match parse_input(c.version(), e) {
                            Ok(ev) => {
                                c.input(ev);
                                n += 1;
                            }
                            Err(msg) => return r.put(err(msg)),
                        }
                    }
                    r.put(json!({"queued": n}))
                });
            }
            "key" => {
                let (m, down) = (s(&v, "mapping").or_else(|| s(&v, "key")).unwrap_or("").to_owned(), b(&v, "down").unwrap_or(true));
                if m.is_empty() {
                    return self.fail(&id, "key needs mapping");
                }
                self.each(&id, &v, move |c, _, r| {
                    c.key(&m, down);
                    r.put(json!({}))
                });
            }
            "mouse" => {
                let (dx, dy) = (f(&v, "dx").unwrap_or(0.0), f(&v, "dy").unwrap_or(0.0));
                self.each(&id, &v, move |c, _, r| {
                    c.mouse_move(dx, dy);
                    r.put(json!({}))
                });
            }
            "hold" | "wait_ticks" | "turn" | "turn_to" | "look_at" | "walk_to" | "jump" | "chat" | "command" | "replay" | "fuzz" | "click_slot" | "click_widget" | "act" => {
                let actions: Result<Vec<Action>, String> = if op == "act" {
                    v.get("actions").and_then(|x| x.as_array()).ok_or_else(|| "act needs actions".to_owned()).and_then(|a| a.iter().map(|e| parse_action(e, s(e, "do").unwrap_or(""))).collect())
                } else {
                    parse_action(&v, &op).map(|a| vec![a])
                };
                let actions = match actions {
                    Ok(a) if !a.is_empty() => a,
                    Ok(_) => return self.fail(&id, "no actions"),
                    Err(e) => return self.fail(&id, e),
                };
                let wait = b(&v, "wait").unwrap_or(false);
                let timeout = Duration::from_millis(i(&v, "timeout_ms").unwrap_or(60_000).max(0) as u64);
                self.each(&id, &v, move |c, now, r| {
                    if !c.is_online() {
                        return r.put(err("bot is not connected"));
                    }
                    let mut last = 0;
                    for a in &actions {
                        last = c.actions.push(a.clone());
                    }
                    if !wait {
                        return r.put(json!({"action": last}));
                    }
                    c.wait(
                        Condition::ActionDone(last),
                        timeout.as_nanos() as u64,
                        now,
                        Box::new(move |res, c| match res {
                            WaitResult::Met => {
                                let (ok, detail) = c.actions.outcome(last).map(|(ok, d)| (ok, d.to_owned())).unwrap_or((false, "outcome forgotten".into()));
                                r.put(json!({"action": last, "ok": ok, "detail": detail, "state": state_json(&c.player_state())}))
                            }
                            other => r.put(json!({"action": last, "ok": false, "detail": wait_json(&other)})),
                        }),
                    );
                });
            }
            "state" => self.each(&id, &v, |c, _, r| r.put(state_json(&c.player_state()))),
            "block" => {
                let (x, y, z) = (i(&v, "x").unwrap_or(0) as i32, i(&v, "y").unwrap_or(0) as i32, i(&v, "z").unwrap_or(0) as i32);
                self.each(&id, &v, move |c, _, r| r.put(c.block_at(x, y, z).map(|bi| block_json(&bi)).unwrap_or(Value::Null)));
            }
            "blocks" => {
                let p = |k: &str| -> Option<[i32; 3]> {
                    let a = v.get(k)?.as_array()?;
                    Some([a.first()?.as_i64()? as i32, a.get(1)?.as_i64()? as i32, a.get(2)?.as_i64()? as i32])
                };
                let (Some(a), Some(bb)) = (p("from"), p("to")) else { return self.fail(&id, "blocks needs from:[x,y,z] and to:[x,y,z]") };
                let lo = [a[0].min(bb[0]), a[1].min(bb[1]), a[2].min(bb[2])];
                let hi = [a[0].max(bb[0]), a[1].max(bb[1]), a[2].max(bb[2])];
                let vol = (0..3).map(|k| (hi[k] - lo[k] + 1) as i64).product::<i64>();
                if vol > 32768 {
                    return self.fail(&id, "blocks: at most 32768 blocks per request");
                }
                // Answer: a palette of names and one index per block in y, z, x order.
                self.each(&id, &v, move |c, _, r| {
                    let mut palette: Vec<&'static str> = Vec::new();
                    let mut idx = Vec::with_capacity(vol as usize);
                    for y in lo[1]..=hi[1] {
                        for z in lo[2]..=hi[2] {
                            for x in lo[0]..=hi[0] {
                                let name = c.block_at(x, y, z).map(|bi| bi.name).unwrap_or("?");
                                let k = palette.iter().position(|n| *n == name).unwrap_or_else(|| {
                                    palette.push(name);
                                    palette.len() - 1
                                });
                                idx.push(k);
                            }
                        }
                    }
                    r.put(json!({"from": lo, "to": hi, "order": "yzx", "palette": palette, "blocks": idx}))
                });
            }
            "raycast" => {
                let max = f(&v, "max").unwrap_or(4.5);
                self.each(&id, &v, move |c, _, r| {
                    r.put(match c.raycast(max) {
                        Some(h) => json!({"pos": h.pos, "point": h.point, "face": h.face, "distance": h.distance, "block": block_json(&h.block)}),
                        None => Value::Null,
                    })
                });
            }
            "entities" => {
                let within = f(&v, "within");
                self.each(&id, &v, move |c, _, r| {
                    let me = c.client.play.as_ref().map(|p| [p.player.get_x(), p.player.get_y(), p.player.get_z()]);
                    let data = golem::data::get(c.version());
                    let mut list = Vec::new();
                    for e in c.obs.entities.values() {
                        let d = me.map(|m| ((e.pos[0] - m[0]).powi(2) + (e.pos[1] - m[1]).powi(2) + (e.pos[2] - m[2]).powi(2)).sqrt());
                        if let (Some(w), Some(d)) = (within, d) {
                            if d > w {
                                continue;
                            }
                        }
                        list.push(json!({"id": e.id, "type": data.registry_name("entity_type", e.kind as u32).unwrap_or("?"), "pos": e.pos, "yaw": e.y_rot, "pitch": e.x_rot, "distance": d,
                            "uuid": format!("{:032x}", e.uuid)}));
                    }
                    r.put(Value::Array(list))
                });
            }
            // The open screen as the client's inventory module has it: class, menu slots with
            // their window positions (where to put the cursor to click them), carried stack.
            "gui" => self.each(&id, &v, |c, _, r| {
                let data = golem::data::get(c.version());
                let inv = &c.client.inventory;
                let name = |item: i32| data.registry_name("item", item as u32).unwrap_or("?").to_owned();
                let slots: Vec<Value> = match inv.containers() {
                    Some(ct) => {
                        let menu = ct.menu();
                        (0..menu.slots.len())
                            .map(|k| {
                                let st = menu.item(&ct.player, k);
                                let pos = inv.slot_window_pos(k).map(|(x, y)| json!([x, y]));
                                json!({"slot": k, "item": if st.count > 0 { Value::from(name(st.item)) } else { Value::Null }, "count": st.count, "pos": pos})
                            })
                            .collect()
                    }
                    None => Vec::new(),
                };
                let carried = inv.carried();
                r.put(json!({"screen": inv.screen_class(), "container": inv.container_id(), "slots": slots,
                    "carried": if carried.count > 0 { json!({"item": name(carried.item), "count": carried.count}) } else { Value::Null },
                    "widgets": golem_client::inventory::widgets(&c.client).into_iter().map(|w| json!({"name": w.name, "pos": [w.x, w.y]})).collect::<Vec<_>>(),
                    "window": [inv.window.screen_width, inv.window.screen_height, inv.window.gui_width, inv.window.gui_height]}))
            }),
            "inventory" => self.each(&id, &v, |c, _, r| {
                let data = golem::data::get(c.version());
                let slots: Vec<Value> = c
                    .obs
                    .inventory
                    .iter()
                    .enumerate()
                    .filter(|(_, sl)| sl.count > 0)
                    .map(|(k, sl)| json!({"slot": k, "item": data.registry_name("item", sl.item as u32).unwrap_or("?"), "count": sl.count}))
                    .collect();
                r.put(json!({"held_slot": c.obs.held_slot, "slots": slots, "screen": c.obs.screen.as_ref().map(|sc| json!({"container": sc.container_id, "kind": sc.kind, "title": sc.title}))}))
            }),
            "pack_prompt" => {
                let accept = b(&v, "accept");
                self.each(&id, &v, move |c, _, r| {
                    let open = c.pack_prompt_open();
                    if let (Some(a), true) = (accept, open) {
                        c.answer_pack_prompt(a);
                    }
                    r.put(json!({"open": open, "answered": accept.is_some() && open}))
                });
            }
            "chat_log" => {
                let after = i(&v, "after").unwrap_or(0) as u64;
                self.each(&id, &v, move |c, _, r| {
                    let lines: Vec<Value> = c.obs.chat.iter().filter(|l| l.seq >= after).map(|l| json!({"seq": l.seq, "kind": l.kind.name(), "sender": l.sender, "text": l.text})).collect();
                    r.put(json!({"next": c.obs.chat_seq, "lines": lines}))
                });
            }
            "wait" => {
                let cond = v.get("cond").cloned().unwrap_or(Value::Null);
                let timeout = Duration::from_millis(i(&v, "timeout_ms").unwrap_or(30_000).max(0) as u64);
                self.each(&id, &v, move |c, now, r| match parse_cond(&cond, c) {
                    Err(e) => r.put(err(e)),
                    Ok(cd) => c.wait(
                        cd,
                        timeout.as_nanos() as u64,
                        now,
                        Box::new(move |res, c| {
                            let mut j = wait_json(&res);
                            j["tick"] = json!(c.ticks);
                            r.put(j)
                        }),
                    ),
                });
            }
            "subscribe" => {
                let mask = event_mask(&strs(&v, "events"));
                if mask == 0 {
                    return self.fail(&id, "subscribe needs events: lifecycle, chat, health, screen, entities, actions, tick, all");
                }
                let rx = self.rt.subscribe(mask);
                let (out, rt) = (self.out.clone(), self.rt.clone());
                std::thread::spawn(move || {
                    let mut names: HashMap<BotId, String> = HashMap::new();
                    while let Ok((bid, ev)) = rx.recv() {
                        let name = names.entry(bid).or_insert_with(|| rt.name_of(bid).unwrap_or_else(|| format!("#{bid}")));
                        if out.send(event_json(name, &ev).to_string()).is_err() {
                            return;
                        }
                    }
                });
                self.reply(&id, json!({"subscribed": mask}));
            }
            "stats" => {
                let t = self.rt.stats();
                self.reply(
                    &id,
                    json!({"bots": t.bots, "online": t.online, "spawned": t.spawned, "cpu_seconds": t.cpu_ns as f64 / 1e9, "ticks": t.ticks,
                        "packets_in": t.packets_in, "packets_out": t.packets_out, "bytes_in": t.bytes_in, "bytes_out": t.bytes_out, "writes": t.writes,
                        "frames_run": t.frames_run, "frames_skipped": t.frames_skipped, "late_frames": t.late_frames, "max_late_ms": t.max_late_ns as f64 / 1e6,
                        "dropped_ticks": t.dropped_ticks, "events_dropped": t.events_dropped, "rss_mb": rss_bytes() as f64 / 1048576.0}),
                );
            }
            other => self.fail(&id, format!("unknown op {other}")),
        }
    }
}

/// A bot's slot in a response; may be filled later (waits). Dropped unanswered (the bot was
/// removed while a wait was pending), it answers with an error so the request still completes.
pub struct Reply {
    agg: AggRef,
    name: String,
    done: bool,
}
impl Reply {
    fn put(mut self, v: Value) {
        self.done = true;
        agg_put(&self.agg, &self.name, v)
    }
}
impl Drop for Reply {
    fn drop(&mut self) {
        if !self.done {
            agg_put(&self.agg, &self.name, err("bot is gone"));
        }
    }
}

/// Resident set size of this process, from /proc.
pub fn rss_bytes() -> u64 {
    std::fs::read_to_string("/proc/self/statm").ok().and_then(|t| t.split_whitespace().nth(1).and_then(|p| p.parse::<u64>().ok())).unwrap_or(0) * 4096
}
