//! Entity tick goldens: replays `crates/client/data/ticks/<ver>/<Scenarios>.txt` (written by
//! `crates/client/golden/java/egolden/GenEntityTicks.java`, format in `egolden/ticks/Cases.java`)
//! without Java. Each case is set up on a fresh `Client` (blocks, the local player parked on a
//! stone block out of the way), its server frames are handed to the client's packet handler before
//! the given ticks, the client's entity tick (`ClientLevel.tickEntities`) runs, and every reported
//! entity must match bit for bit: position, delta movement, rotation, bounding box, onGround, or
//! being gone.
//!
//! ```sh
//! heavy cargo test --release -p golem-client entities::golden -- --nocapture
//! TICKS_ONLY=FallingBlockTicks,ItemEntityTicks TICKS_VER=26.2 heavy cargo test --release -p golem-client entities::golden -- --nocapture
//! ```
//!
//! Every file present is a gate: all its cases must pass. A class whose port is not finished
//! keeps its data file out of `data/ticks/` until it passes.

use crate::client::{Client, Config, Play};
use golem::data;
use golem_math::Vec3;
use golem_proto::{State, Version};
use golem_world::Level;

/// `Cases.CHUNK_MIN` / `CHUNK_MAX` / `PX, PY, PZ`.
const CHUNK_MIN: i32 = -2;
const CHUNK_MAX: i32 = 1;
const PLAYER: (f64, f64, f64) = (-24.5, 100.0, -24.5);

struct Case {
    name: String,
    ticks: i32,
    blocks: Vec<(i32, i32, i32, u16)>,
    frames: Vec<(i32, Vec<u8>)>,
    /// (tick, id, fields) where fields is `None` for "gone"
    rows: Vec<(i32, i32, Option<Vec<String>>)>,
}

fn parse(text: &str) -> Vec<Case> {
    let mut cases = Vec::new();
    let mut cur: Option<Case> = None;
    let hex = |s: &str| -> Vec<u8> { (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect() };
    for line in text.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        match f.first().copied() {
            Some("case") => cur = Some(Case { name: f[1].to_owned(), ticks: f[2].parse().unwrap(), blocks: Vec::new(), frames: Vec::new(), rows: Vec::new() }),
            Some("block") => cur.as_mut().unwrap().blocks.push((f[1].parse().unwrap(), f[2].parse().unwrap(), f[3].parse().unwrap(), f[4].parse().unwrap())),
            Some("frame") => cur.as_mut().unwrap().frames.push((f[1].parse().unwrap(), hex(f[2]))),
            Some("e") => {
                let (t, id) = (f[1].parse().unwrap(), f[2].parse().unwrap());
                let fields = if f[3] == "gone" { None } else { Some(f[3..].iter().map(|s| s.to_string()).collect()) };
                cur.as_mut().unwrap().rows.push((t, id, fields));
            }
            Some("end") => cases.push(cur.take().unwrap()),
            _ => {}
        }
    }
    cases
}

fn config(v: Version) -> Config {
    use golem_proto::types::{ChatVisibility, ClientInformation, HumanoidArm, ParticleStatus};
    Config {
        version: v,
        host: "localhost".into(),
        port: 25565,
        name: "golem".into(),
        uuid: 0x676F6C656D00_0000_0000_0000_0001,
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
    }
}

fn varint(mut v: u32, out: &mut Vec<u8>) {
    loop {
        if v & !0x7f == 0 {
            out.push(v as u8);
            return;
        }
        out.push((v as u8 & 0x7f) | 0x80);
        v >>= 7;
    }
}

fn setup(v: Version, case: &Case) -> Client {
    let d = data::get(v);
    let mut c = Client::new(config(v));
    c.state = State::Play;
    let air = d.default_state("minecraft:air").unwrap_or(0) as u16;
    let void_air = d.default_state("minecraft:void_air").unwrap_or(air as u32) as u16;
    let n = d.states().len();
    let bits = if n <= 1 { 0 } else { (usize::BITS - (n - 1).leading_zeros()) as u8 };
    let mut level = Level::new(-64, 384, bits, 0, air, void_air);
    let mut section = Vec::new();
    for _ in 0..level.section_count() {
        section.extend_from_slice(&[0, 0, 0, 0, 0]);
        varint(air as u32, &mut section);
        section.extend_from_slice(&[0, 0]);
    }
    for cx in CHUNK_MIN..=CHUNK_MAX {
        for cz in CHUNK_MIN..=CHUNK_MAX {
            level.load_chunk(cx, cz, &section).expect("empty chunk");
        }
    }
    let stone = d.default_state("minecraft:stone").unwrap() as u16;
    let sv = super::vehicles::sim_ver(v);
    let mut player = golem_sim::LocalPlayer::new(sv);
    player.snap_to(PLAYER.0, PLAYER.1, PLAYER.2, 0.0, 0.0);
    c.play = Some(Play::for_tests(level, player));
    // the rig's setBlock: as a server block update through the client's own packet handler, so
    // the level (and whatever it keeps per section) changes the way the client's would
    let mut set_block = |c: &mut Client, x: i32, y: i32, z: i32, s: u16| {
        let p = golem_proto::cb::CbPlayPacket::BlockUpdate(golem_proto::cb::play::BlockUpdate { pos: golem::wire::BlockPos { x, y, z }, block_state: s as i32 });
        let mut w = golem::wire::Wr::new();
        p.encode(v, &mut w).expect("block_update");
        c.handle(&w.buf);
    };
    set_block(&mut c, PLAYER.0.floor() as i32, PLAYER.1 as i32 - 1, PLAYER.2.floor() as i32, stone);
    for &(x, y, z, s) in &case.blocks {
        set_block(&mut c, x, y, z, s);
    }
    // ClientLevel.onChunkLoaded: the chunks' entity sections tick (GenEntityTicks does the same)
    for cx in CHUNK_MIN..=CHUNK_MAX {
        for cz in CHUNK_MIN..=CHUNK_MAX {
            super::chunk_ticking(&mut c.entities, cx, cz, true);
        }
    }
    let env = crate::inventory::env::build(&c);
    c.inventory.cont = Some(golem_menu::Containers::new(&env));
    c.inventory.env = Some(env);
    c
}

fn bits(v: f64) -> String {
    format!("{:016x}", v.to_bits())
}

/// golem's state of entity `id` in the golden's columns (without the extra column).
fn row(c: &Client, id: i32) -> Option<Vec<String>> {
    let e = c.entities.entity(id)?;
    let (p, d, bb) = (e.position, e.delta_movement, e.bb);
    Some(vec![
        bits(p.x),
        bits(p.y),
        bits(p.z),
        bits(d.x),
        bits(d.y),
        bits(d.z),
        format!("{:08x}", e.y_rot.to_bits()),
        format!("{:08x}", e.x_rot.to_bits()),
        bits(bb.min_x),
        bits(bb.min_y),
        bits(bb.min_z),
        bits(bb.max_x),
        bits(bb.max_y),
        bits(bb.max_z),
        e.on_ground.to_string(),
    ])
}

const NAMES: [&str; 15] = ["x", "y", "z", "dx", "dy", "dz", "yRot", "xRot", "minX", "minY", "minZ", "maxX", "maxY", "maxZ", "onGround"];

fn show(cols: &[String]) -> String {
    cols.iter()
        .enumerate()
        .take(NAMES.len())
        .map(|(i, s)| match i {
            6 | 7 => format!("{}={}", NAMES[i], f32::from_bits(u32::from_str_radix(s, 16).unwrap())),
            14 => format!("{}={}", NAMES[i], s),
            _ => format!("{}={}", NAMES[i], f64::from_bits(u64::from_str_radix(s, 16).unwrap())),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Runs one case; `Err` describes the first difference.
fn run(v: Version, case: &Case) -> Result<(), String> {
    let mut c = setup(v, case);
    let mut rows = case.rows.iter().peekable();
    for t in 0..case.ticks {
        for (ft, f) in &case.frames {
            if *ft == t {
                c.handle(f);
            }
        }
        super::tick::tick_entities(&mut c);
        while let Some((rt, id, want)) = rows.peek() {
            if *rt != t {
                break;
            }
            let got = row(&c, *id);
            match (want, &got) {
                (None, None) => {}
                (None, Some(g)) => return Err(format!("tick {t} entity {id}: vanilla gone, golem {}", show(g))),
                (Some(w), None) => return Err(format!("tick {t} entity {id}: golem gone, vanilla {}", show(w))),
                (Some(w), Some(g)) => {
                    let n = NAMES.len();
                    if w[..n] != g[..n] {
                        let diff: Vec<&str> = (0..n).filter(|&i| w[i] != g[i]).map(|i| NAMES[i]).collect();
                        return Err(format!("tick {t} entity {id}: {} differ\n  vanilla {}\n  golem   {}", diff.join(","), show(w), show(g)));
                    }
                }
            }
            rows.next();
        }
    }
    let _ = Vec3::ZERO;
    Ok(())
}

fn env_list(name: &str) -> Vec<String> {
    std::env::var(name).map(|s| s.split(',').map(|x| x.trim().to_owned()).filter(|x| !x.is_empty()).collect()).unwrap_or_default()
}

#[test]
fn entity_tick_goldens() {
    let only = env_list("TICKS_ONLY");
    let vers = env_list("TICKS_VER");
    let mut failures = Vec::new();
    let mut total = 0;
    for (v, name) in [(Version::V26_1, "26.1.2"), (Version::V26_2, "26.2"), (Version::V26_3, "26.3")] {
        if !vers.is_empty() && !vers.iter().any(|x| x == name) {
            continue;
        }
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/ticks").join(name);
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        let mut files: Vec<_> = rd.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "txt")).collect();
        files.sort();
        for path in files {
            let stem = path.file_stem().unwrap().to_string_lossy().to_string();
            if !only.is_empty() && !only.contains(&stem) {
                continue;
            }
            let cases = parse(&std::fs::read_to_string(&path).unwrap());
            let mut passed = 0;
            for case in &cases {
                total += 1;
                match run(v, case) {
                    Ok(()) => passed += 1,
                    Err(e) => failures.push(format!("{name} {stem}/{}: {e}", case.name)),
                }
            }
            println!("{name} {stem}: {passed}/{} cases", cases.len());
        }
    }
    for f in &failures {
        println!("FAIL {f}");
    }
    assert!(failures.is_empty(), "{} of {total} entity tick cases fail", failures.len());
}
