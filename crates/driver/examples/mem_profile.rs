//! Where a connection's memory goes: replay a tape's clientbound packets into a `Client` under a
//! counting allocator and attribute the change in live heap bytes to each packet type.
//!
//!     cargo run --release -p golem-driver --example mem_profile -- lab/tapes/26.2/default-world-walk.tape
//!
//! Output: live bytes after each protocol phase, then the packet types that left the most memory
//! behind (net growth of live bytes while handling them, summed), as `state:id`.

use golem::tape::{Event, Proto, Tape};
use golem_client::{Client, Config};
use golem_proto::types::{ChatVisibility, ClientInformation, HumanoidArm, ParticleStatus};
use golem_proto::Version;
use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::HashMap;
use std::sync::atomic::{AtomicIsize, Ordering};

struct Counting;
static LIVE: AtomicIsize = AtomicIsize::new(0);
static TRACE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
thread_local!(static IN_TRACE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
/// With TRACE on, print where every allocation of 8 kB or more comes from (`--trace`).
fn trace(size: usize) {
    if size >= 8192 && TRACE.load(Ordering::Relaxed) && !IN_TRACE.with(|t| t.replace(true)) {
        let bt = std::backtrace::Backtrace::force_capture().to_string();
        let frames: Vec<&str> = bt.lines().filter(|l| l.contains("golem") && !l.contains("mem_profile") && !l.contains("at /")).take(4).collect();
        eprintln!("alloc {size}: {}", frames.join(" <- "));
        IN_TRACE.with(|t| t.set(false));
    }
}
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        LIVE.fetch_add(l.size() as isize, Ordering::Relaxed);
        trace(l.size());
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        LIVE.fetch_sub(l.size() as isize, Ordering::Relaxed);
        System.dealloc(p, l)
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        LIVE.fetch_add(n as isize - l.size() as isize, Ordering::Relaxed);
        trace(n);
        System.realloc(p, l, n)
    }
}
#[global_allocator]
static A: Counting = Counting;

fn live() -> isize {
    LIVE.load(Ordering::Relaxed)
}

fn main() {
    let path = std::env::args().nth(1).expect("tape path");
    let players: Option<usize> = std::env::args().skip_while(|a| a != "--players").nth(1).and_then(|n| n.parse().ok());
    let bytes = std::fs::read(&path).expect("read tape");
    let tape = Tape::new(&bytes).expect("tape");
    let v = tape.meta().and_then(|m| m.protocol()).and_then(|p| match p {
        775 => Some(Version::V26_1),
        776 => Some(Version::V26_2),
        777 => Some(Version::V26_3),
        _ => None,
    });
    let v = v.unwrap_or(Version::V26_2);
    // Game data and lazily built tables are shared by every bot: the first replay pays for them,
    // the second one shows what one more connection costs.
    let _ = golem::data::get(v);
    let mut keep = Vec::new();
    for run in 1..=2 {
    println!("== replay {run}{}", if run == 1 { " (includes process-wide tables built on first use)" } else { " (one more connection)" });
    let base = live();
    let mut c = Client::new(Config {
        version: v,
        host: "localhost".into(),
        port: 25565,
        name: "golem".into(),
        uuid: golem_client::crypto::offline_uuid("golem"),
        brand: "vanilla".into(),
        information: ClientInformation {
            language: "en_us".into(),
            view_distance: 12,
            chat_visibility: ChatVisibility::Full,
            chat_colors: true,
            model_customisation: 0x7f,
            main_hand: HumanoidArm::Right,
            text_filtering_enabled: false,
            allows_listing: true,
            particle_status: ParticleStatus::All,
        },
        sensitivity: 0.5,
        invert_mouse_x: false,
        invert_mouse_y: false,
        auto_jump: false,
        sprint_window: 7,
    });
    c.start();
    while c.pop_out().is_some() {}
    println!("size_of::<Client>() = {} bytes; after Client::new + start: {} kB", std::mem::size_of::<Client>(), (live() - base) / 1024);
    let mut by_kind: HashMap<(u8, i32), (isize, u32)> = HashMap::new();
    let mut last_proto = Proto::Login;
    let mut ticks = 0u32;
    let mut phase_mark = Vec::new();
    for rec in tape.records() {
        let Ok(rec) = rec else { break };
        c.set_time_nanos(rec.nanos as i64);
        match rec.event {
            Event::PacketIn(p) => {
                if p.proto as u8 != last_proto as u8 {
                    phase_mark.push((format!("{:?}", last_proto), (live() - base) / 1024));
                    last_proto = p.proto;
                }
                let before = live();
                c.handle(p.frame);
                c.run_frame();
                while c.pop_out().is_some() {}
                c.net_events.clear();
                let e = by_kind.entry((p.proto as u8, p.id().unwrap_or(-1))).or_default();
                e.0 += live() - before;
                e.1 += 1;
            }
            Event::TickStart { .. } => {
                let before = live();
                c.player_section_compiled();
                c.tick();
                while c.pop_out().is_some() {}
                ticks += 1;
                let e = by_kind.entry((255, 0)).or_default();
                e.0 += live() - before;
                e.1 += 1;
            }
            _ => {}
        }
    }
    phase_mark.push((format!("{:?} (end, {ticks} ticks)", last_proto), (live() - base) / 1024));
    for (p, kb) in &phase_mark {
        println!("live after {p:<28} {kb:>8} kB");
    }
    if let Some(pl) = &c.play {
        println!("chunks loaded: {}", pl.level.chunk_count());
    }
    println!("entities: {}", c.entities.store.len());
    let mut rows: Vec<_> = by_kind.into_iter().collect();
    rows.sort_by_key(|(_, (b, _))| -*b);
    println!("{:<12} {:>10} {:>7}", "state:id", "net kB", "count");
    for ((st, id), (b, n)) in rows.iter().take(15) {
        let name = if *st == 255 { "ticks".to_string() } else { format!("{st}:{id}") };
        println!("{name:<12} {:>10} {n:>7}", b / 1024);
    }
    if let Some(n) = players {
        tab_list(&mut c, v, n);
    }
    keep.push(c);
    }
}

/// What a tab list of `n` other players costs one connection: one `player_info_update` as a
/// vanilla server sends it on join (every action; no chat session, offline mode), through the
/// client and through the driver's observer.
fn tab_list(c: &mut Client, v: Version, n: usize) {
    use golem_proto::cb::play::{player_info_action as a, PlayerInfoEntry, PlayerInfoUpdate};
    use golem_proto::C;
    let entries: Vec<PlayerInfoEntry> = (0..n)
        .map(|i| PlayerInfoEntry {
            profile_id: 0x1234_5678_0000_0000_0000_0000_0000_0000u128 + i as u128,
            profile: Some((format!("player{i}"), Vec::new())),
            chat_session: Some(None),
            game_mode: Some(0),
            listed: Some(true),
            latency: Some(42),
            display_name: Some(None),
            list_order: Some(0),
            show_hat: Some(true),
        })
        .collect();
    let p = PlayerInfoUpdate { actions: 0xff, entries };
    let _ = a::ADD_PLAYER;
    let mut w = golem::wire::Wr::new();
    w.varint(golem::version::CbPlay::PlayerInfoUpdate.id(v.idx()).expect("id"));
    PlayerInfoUpdate::enc(&p, &mut w, v);
    let frame = w.buf;
    let before = live();
    TRACE.store(std::env::args().any(|a| a == "--trace"), Ordering::Relaxed);
    c.handle(&frame);
    c.run_frame();
    TRACE.store(false, Ordering::Relaxed);
    let client = live() - before;
    let mut obs = golem_driver::observe::Observer::new(v, true);
    let mut seen = Vec::new();
    let before = live();
    obs.on_play_frame(v, &frame, &mut seen);
    let observer = live() - before;
    println!("tab list of {n}: client {} B per player, driver observer {} B per player", client / n as isize, observer / n as isize);
}
