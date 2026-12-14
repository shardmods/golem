//! golem: join a server interactively, serve the control protocol, or run a load benchmark.
//!
//!   golem join <host:port> --name X [--version 26.2] [--fps 60|fast] [--view 12]
//!   golem serve [--unix /tmp/golem.sock] [--tcp 127.0.0.1:25600] [--shards N] [--joins-per-second R]
//!   golem bench <host:port> --bots N [--seconds S] [--view D] [--shards N] [--joins-per-second R]
//!                [--fps F|fast] [--flush packet|burst] [--move] [--no-entities] [--json]

use golem_driver::bot::{EV_ALL_BUT_TICK, EV_LIFECYCLE};
use golem_driver::serve::{self, Conn};
use golem_driver::{Action, BotConfig, ChunkCost, Event, FlushMode, FrameModel, Runtime, RuntimeConfig, Version};
use std::io::BufRead;
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Args {
    pos: Vec<String>,
    opts: std::collections::HashMap<String, String>,
}

impl Args {
    fn parse(it: impl Iterator<Item = String>) -> Args {
        let mut a = Args { pos: Vec::new(), opts: Default::default() };
        let v: Vec<String> = it.collect();
        let mut k = 0;
        while k < v.len() {
            if let Some(name) = v[k].strip_prefix("--") {
                let flag = k + 1 >= v.len() || v[k + 1].starts_with("--");
                if flag {
                    a.opts.insert(name.to_owned(), "true".into());
                } else {
                    a.opts.insert(name.to_owned(), v[k + 1].clone());
                    k += 1;
                }
            } else {
                a.pos.push(v[k].clone());
            }
            k += 1;
        }
        a
    }
    fn get(&self, k: &str) -> Option<&str> {
        self.opts.get(k).map(|s| s.as_str())
    }
    fn num<T: std::str::FromStr>(&self, k: &str, default: T) -> T {
        match self.get(k) {
            None => default,
            Some(s) => s.parse().unwrap_or_else(|_| die(&format!("--{k}: cannot read {s:?}"))),
        }
    }
    fn has(&self, k: &str) -> bool {
        self.opts.contains_key(k)
    }
}

fn die(msg: &str) -> ! {
    eprintln!("golem: {msg}");
    std::process::exit(2);
}

fn usage() -> ! {
    eprintln!(
        "usage:\n  golem join <host:port> --name NAME [--version 26.2] [--fps N|fast] [--view N]\n  golem serve [--unix PATH] [--tcp 127.0.0.1:PORT] [--shards N] [--joins-per-second R]\n  golem bench <host:port> --bots N [--seconds S] [--view N] [--shards N] [--joins-per-second R] [--fps N|fast] [--flush packet|burst] [--move] [--no-entities] [--json]"
    );
    std::process::exit(2);
}

fn bot_config(a: &Args, name: &str, addr: &str) -> BotConfig {
    // ServerAddress.parseString, as the multiplayer screen parses what was typed.
    let sa = golem_driver::resolve::ServerAddress::parse(addr);
    let (host, port) = (sa.host.as_str(), sa.port);
    let version = Version::parse(a.get("version").unwrap_or("26.2")).unwrap_or_else(|| die("--version must be 26.1.2, 26.2 or 26.3"));
    let mut c = BotConfig::new(name, host, port, version);
    c.view_distance = a.num("view", 12u8);
    match a.get("fps") {
        Some("fast") => c.frame = Some(FrameModel::fast()),
        Some(n) => c.frame = Some(FrameModel::limited(n.parse().unwrap_or_else(|_| die("--fps takes a number or 'fast'")))),
        None => {}
    }
    match a.get("flush") {
        Some("burst") => c.flush = FlushMode::PerBurst,
        Some("packet") | None => {}
        Some(_) => die("--flush takes packet or burst"),
    }
    if a.get("chunk-cost") == Some("measured") {
        c.chunk_cost = ChunkCost::Measured;
    }
    if a.has("no-entities") {
        c.track_entities = false;
    }
    c.sensitivity = a.num("sensitivity", 0.5f64);
    c
}

fn main() {
    let mut argv = std::env::args().skip(1);
    let Some(cmd) = argv.next() else { usage() };
    let a = Args::parse(argv);
    match cmd.as_str() {
        "join" => join(&a),
        "serve" => serve_cmd(&a),
        "bench" => bench(&a),
        _ => usage(),
    }
}

fn runtime(a: &Args, default_shards: usize) -> Arc<Runtime> {
    Runtime::new(RuntimeConfig { shards: a.num("shards", default_shards), joins_per_second: a.num("joins-per-second", 0.0), blocking_threads: 2, pin: a.has("pin"),
        dns_servers: a.get("dns").map(|d| d.split(',').map(|s| s.parse().unwrap_or_else(|_| die("--dns takes ip:port[,ip:port]"))).collect()),
        blocklist: !a.has("no-blocklist") }).unwrap_or_else(|e| die(&format!("cannot start: {e}")))
}

fn serve_cmd(a: &Args) {
    let rt = runtime(a, 0);
    let unix = a.get("unix").map(|s| s.to_owned());
    let tcp = a.get("tcp").map(|s| s.to_owned());
    if unix.is_none() && tcp.is_none() {
        die("serve needs --unix PATH and/or --tcp 127.0.0.1:PORT");
    }
    let mut threads = Vec::new();
    if let Some(p) = unix {
        let rt = rt.clone();
        eprintln!("golem: serving on unix socket {p} ({} shards)", rt.shard_count());
        threads.push(std::thread::spawn(move || {
            if let Err(e) = serve::serve_unix(rt, &p) {
                die(&format!("{p}: {e}"));
            }
        }));
    }
    if let Some(addr) = tcp {
        let rt = rt.clone();
        eprintln!("golem: serving on tcp {addr}");
        threads.push(std::thread::spawn(move || {
            if let Err(e) = serve::serve_tcp(rt, &addr) {
                die(&format!("{addr}: {e}"));
            }
        }));
    }
    for t in threads {
        let _ = t.join();
    }
}

/// Interactive session with one bot. Lines on stdin:
///   text            say it in chat          /cmd args       run a command
///   .w N | .s N | .a N | .d N               hold a movement key for N ticks
///   .jump  .sneak N  .sprint N              (sprint = forward + sprint)
///   .turn DX DY     mouse counts            .look YAW PITCH
///   .goto X Z       walk there              .state  .ray  .inv  .ents  .quit
///   {json}          a raw protocol request (see README.md)
fn join(a: &Args) {
    let Some(addr) = a.pos.first() else { usage() };
    let name = a.get("name").unwrap_or("Golem").to_owned();
    let rt = runtime(a, 1);
    let events = rt.subscribe(EV_ALL_BUT_TICK & !golem_driver::bot::EV_ENTITIES);
    let bot = rt.spawn(bot_config(a, &name, addr)).unwrap_or_else(|e| die(&e.to_string()));
    let (out, rx) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        while let Ok(l) = rx.recv() {
            println!("{l}");
        }
    });
    let ev_out = out.clone();
    std::thread::spawn(move || {
        while let Ok((_, ev)) = events.recv() {
            let line = match &ev {
                Event::Chat(l) => match &l.sender {
                    Some(s) => format!("<{s}> {}", l.text),
                    None => format!("[{}] {}", l.kind.name(), l.text),
                },
                Event::Disconnected { reason } => {
                    println!("* disconnected: {reason}");
                    std::process::exit(0);
                }
                other => format!("* {}", serve::event_json("", other)),
            };
            if ev_out.send(line).is_err() {
                return;
            }
        }
    });
    let mut conn = Conn { rt: rt.clone(), out };
    let q = |s: &str| serde_json::Value::from(s).to_string();
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let w: Vec<&str> = line.split_whitespace().collect();
        let n = |k: usize, d: f64| w.get(k).and_then(|s| s.parse::<f64>().ok()).unwrap_or(d);
        let hold = |key: &str| format!(r#"{{"op":"hold","key":"{key}","ticks":{}}}"#, n(1, 10.0) as u32);
        let req = match w[0] {
            _ if line.starts_with('{') => line.to_owned(),
            ".quit" => break,
            ".w" => hold("key.forward"),
            ".s" => hold("key.back"),
            ".a" => hold("key.left"),
            ".d" => hold("key.right"),
            ".sneak" => hold("key.sneak"),
            ".sprint" => format!(r#"{{"op":"hold","keys":["key.forward","key.sprint"],"ticks":{}}}"#, n(1, 20.0) as u32),
            ".jump" => r#"{"op":"jump"}"#.to_owned(),
            ".turn" => format!(r#"{{"op":"turn","dx":{},"dy":{}}}"#, n(1, 0.0), n(2, 0.0)),
            ".look" => format!(r#"{{"op":"turn_to","yaw":{},"pitch":{}}}"#, n(1, 0.0), n(2, 0.0)),
            ".goto" => format!(r#"{{"op":"walk_to","x":{},"z":{},"wait":true}}"#, n(1, 0.0), n(2, 0.0)),
            ".state" => r#"{"op":"state"}"#.to_owned(),
            ".ray" => r#"{"op":"raycast"}"#.to_owned(),
            ".inv" => r#"{"op":"inventory"}"#.to_owned(),
            ".ents" => r#"{"op":"entities","within":16}"#.to_owned(),
            _ if line.starts_with('/') => format!(r#"{{"op":"command","text":{}}}"#, q(&line[1..])),
            _ if line.starts_with('.') => {
                println!("* unknown command {}", w[0]);
                continue;
            }
            _ => format!(r#"{{"op":"chat","text":{}}}"#, q(line)),
        };
        conn.handle_line(&req);
    }
    bot.disconnect();
    std::thread::sleep(Duration::from_millis(100));
    rt.shutdown();
}

fn process_cpu_ns() -> u64 {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: plain syscall writing into a local.
    unsafe { libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, &mut ts) };
    ts.tv_sec as u64 * 1_000_000_000 + ts.tv_nsec as u64
}

/// Connect N bots, let them settle, then measure CPU and memory over a window.
fn bench(a: &Args) {
    let Some(addr) = a.pos.first() else { usage() };
    let bots: usize = a.num("bots", 100);
    let seconds: u64 = a.num("seconds", 30);
    let settle: u64 = a.num("settle", 10);
    let prefix = a.get("prefix").unwrap_or("b").to_owned();
    let json = a.has("json");
    let rt = runtime(a, 1);
    let rss0 = serve::rss_bytes();
    let events = rt.subscribe(EV_LIFECYCLE);
    let t0 = Instant::now();
    let mut handles = Vec::with_capacity(bots);
    for k in 0..bots {
        handles.push(rt.spawn(bot_config(a, &format!("{prefix}{k}"), addr)).unwrap_or_else(|e| die(&e.to_string())));
    }
    // Wait for everyone to be in the world.
    let join_timeout = Duration::from_secs(a.num("join-timeout", 120 + bots as u64 / 5));
    let (mut spawned, mut lost) = (0usize, 0usize);
    let mut reasons: std::collections::BTreeMap<String, usize> = Default::default();
    while spawned + lost < bots && t0.elapsed() < join_timeout {
        match events.recv_timeout(Duration::from_millis(500)) {
            Ok((_, Event::Spawned)) => spawned += 1,
            Ok((_, Event::Disconnected { reason })) => {
                lost += 1;
                let mut r = reason;
                r.truncate(120);
                *reasons.entry(r).or_default() += 1;
            }
            _ => {}
        }
    }
    let join_secs = t0.elapsed().as_secs_f64();
    if !json {
        eprintln!("joined: {spawned}/{bots} in {join_secs:.1}s ({lost} lost) {reasons:?}");
    }
    if a.has("move") {
        // Everyone walks a square, turning with the mouse between sides: physics, movement
        // packets and rotation every tick.
        for (k, h) in handles.iter().enumerate() {
            let turn = if k % 2 == 0 { 600 } else { -600 };
            for _ in 0..(seconds + settle) / 4 + 2 {
                let _ = h.act(Action::HoldMany { mappings: vec!["key.forward".into()], ticks: 40 });
                let _ = h.act(Action::TurnBy { dx: turn, dy: 0 });
                let _ = h.act(Action::Jump);
            }
        }
    }
    std::thread::sleep(Duration::from_secs(settle));
    while events.try_recv().is_ok() {}
    let s0 = rt.shard_stats();
    let (c0, w0) = (process_cpu_ns(), Instant::now());
    std::thread::sleep(Duration::from_secs(seconds));
    let s1 = rt.shard_stats();
    let (c1, wall) = (process_cpu_ns(), w0.elapsed().as_secs_f64());
    let rss = serve::rss_bytes();
    let mut dropped = 0usize;
    while let Ok((_, ev)) = events.try_recv() {
        if matches!(ev, Event::Disconnected { .. }) {
            dropped += 1;
        }
    }
    let (mut t0s, mut t1s) = (golem_driver::shard::ShardStats::default(), golem_driver::shard::ShardStats::default());
    for s in &s0 {
        t0s.add(s);
    }
    for s in &s1 {
        t1s.add(s);
    }
    let online = t1s.spawned.max(1) as f64;
    let shard_cpu = (t1s.cpu_ns - t0s.cpu_ns) as f64 / 1e9;
    let proc_cpu = (c1 - c0) as f64 / 1e9;
    let busiest = s0.iter().zip(&s1).map(|(x, y)| (y.cpu_ns - x.cpu_ns) as f64 / 1e9 / wall).fold(0.0, f64::max);
    let d = |f: fn(&golem_driver::shard::ShardStats) -> u64| (f(&t1s) - f(&t0s)) as f64;
    let report = serde_json::json!({
        "bots": bots, "spawned": spawned, "online_at_end": t1s.spawned, "lost_while_joining": lost, "lost_during_window": dropped,
        "join_seconds": join_secs, "window_seconds": wall, "shards": rt.shard_count(),
        "cpu_ms_per_bot_second": shard_cpu * 1000.0 / wall / online,
        "process_cpu_ms_per_bot_second": proc_cpu * 1000.0 / wall / online,
        "busiest_shard_utilisation": busiest,
        "rss_mb": rss as f64 / 1048576.0, "rss_kb_per_bot": (rss.saturating_sub(rss0)) as f64 / 1024.0 / online,
        "ticks_per_bot_second": d(|s| s.ticks) / wall / online,
        "packets_in_per_bot_second": d(|s| s.packets_in) / wall / online,
        "packets_out_per_bot_second": d(|s| s.packets_out) / wall / online,
        "kb_in_per_bot_second": d(|s| s.bytes_in) / 1024.0 / wall / online,
        "writes_per_bot_second": d(|s| s.writes) / wall / online,
        "frames_run_per_bot_second": d(|s| s.frames_run) / wall / online,
        "late_frames": d(|s| s.late_frames), "max_late_ms": t1s.max_late_ns as f64 / 1e6, "dropped_ticks": d(|s| s.dropped_ticks),
        "disconnect_reasons": reasons,
    });
    if json {
        println!("{report}");
    } else {
        println!("{}", serde_json::to_string_pretty(&report).unwrap());
    }
    rt.shutdown();
}
