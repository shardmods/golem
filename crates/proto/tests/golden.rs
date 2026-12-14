//! Golden tests against the real game.
//!
//! `golden/<ver>.txt` is produced by `golden/regen.sh`: every sample packet (see
//! `golem_proto::samples`) is decoded by the real game's protocol codec, re-encoded by it,
//! and dumped field by field. Here we require, for every line:
//!   * the game accepted the frame and re-encoded it to identical bytes (`ok`),
//!   * our decoder consumes the game's bytes exactly and re-encodes them identically,
//!   * the sample generator still produces exactly those bytes,
//!   * scalar fields that share a name with the game's field dump have the same value.

use golem_proto::samples::{parse_state, samples, state_name};
use golem_proto::{decode_clientbound, decode_serverbound, State, Version, Wr};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Frames the game decodes lossily, so its re-encoding legitimately differs from the input.
const LOSSY_IN_GAME: &[&str] = &[
    // The vanilla client sends a null payload (0x00); the server materialises a discarded
    // payload object which writes as "present" (0x01).
    "login c2s custom_query_answer#1",
];

/// Field names skipped by the cross-check: rotations (the game unpacks the wire byte to
/// degrees) and names too generic to pair up reliably.
const UNIT_DIFFERS: &[&str] = &["y_rot", "x_rot", "y_head_rot", "x", "y", "z", "id"];

struct Line {
    state: State,
    serverbound: bool,
    label: String,
    name: String,
    status: String,
    hex: String,
    dump: String,
}

fn unhex(h: &str) -> Vec<u8> {
    (0..h.len() / 2).map(|i| u8::from_str_radix(&h[i * 2..i * 2 + 2], 16).unwrap()).collect()
}
fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn load(ver: &str) -> Vec<Line> {
    let path = format!("{}/golden/{ver}.txt", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let (head, dump) = l.split_once(" | ").unwrap_or((l.trim_end_matches(" |"), ""));
            let p: Vec<&str> = head.split(' ').collect();
            Line {
                state: parse_state(p[0]).unwrap(),
                serverbound: p[1] == "c2s",
                label: p[2].to_owned(),
                name: p[3].to_owned(),
                status: p[4].to_owned(),
                hex: p.get(5).copied().unwrap_or("").to_owned(),
                dump: dump.to_owned(),
            }
        })
        .collect()
}

fn decode_debug_and_reencode(state: State, serverbound: bool, v: Version, frame: &[u8]) -> Result<(String, Vec<u8>, &'static str), String> {
    let mut w = Wr::new();
    if serverbound {
        let p = decode_serverbound(state, v, frame).map_err(|e| e.to_string())?;
        p.encode(v, &mut w).map_err(|e| e.to_string())?;
        Ok((format!("{p:?}"), w.buf, p.name()))
    } else {
        let p = decode_clientbound(state, v, frame).map_err(|e| e.to_string())?;
        p.encode(v, &mut w).map_err(|e| e.to_string())?;
        Ok((format!("{p:?}"), w.buf, p.name()))
    }
}

fn snake(camel: &str) -> String {
    let mut out = String::new();
    for c in camel.chars() {
        if c.is_ascii_uppercase() {
            out.push('_');
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// `name<sep>scalar` pairs found in a debug-ish string.
fn leaves(text: &str, sep: &str) -> Vec<(String, String)> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(off) = text[i..].find(sep) {
        let at = i + off;
        let mut s = at;
        while s > 0 && (b[s - 1].is_ascii_alphanumeric() || b[s - 1] == b'_') {
            s -= 1;
        }
        let name = &text[s..at];
        let rest = &text[at + sep.len()..];
        let val: String = if let Some(stripped) = rest.strip_prefix('"') {
            match stripped.find('"') {
                Some(e) => format!("\"{}\"", &stripped[..e]),
                None => String::new(),
            }
        } else {
            rest.chars().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '+')).collect()
        };
        if !name.is_empty() && !val.is_empty() {
            out.push((name.to_owned(), val));
        }
        i = at + sep.len();
    }
    out
}

fn same_scalar(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    match (a.parse::<f64>(), b.parse::<f64>()) {
        (Ok(x), Ok(y)) => x == y || (x - y).abs() <= 1e-6 * x.abs().max(y.abs()),
        _ => false,
    }
}

/// Compare scalar fields of our `Debug` output with the game's reflective dump, by field name.
/// Returns (compared, mismatches).
fn leaf_check(ours: &str, game: &str) -> (usize, Vec<String>) {
    let mut game_vals: HashMap<String, Vec<String>> = HashMap::new();
    for (k, v) in leaves(game, "=") {
        game_vals.entry(snake(&k)).or_default().push(v);
    }
    let mut our_vals: HashMap<String, Vec<String>> = HashMap::new();
    for (k, v) in leaves(ours, ": ") {
        our_vals.entry(k).or_default().push(v);
    }
    let mut compared = 0;
    let mut bad = Vec::new();
    let scalar = |x: &str| x.starts_with('"') || x.parse::<f64>().is_ok() || x == "true" || x == "false";
    for (k, ov) in &our_vals {
        // Only names that are unambiguous on both sides.
        let Some(gv) = game_vals.get(k) else { continue };
        if ov.len() != 1 || gv.len() != 1 || !scalar(&ov[0]) || !scalar(&gv[0]) || UNIT_DIFFERS.contains(&k.as_str()) {
            continue;
        }
        compared += 1;
        if !same_scalar(&gv[0], &ov[0]) {
            bad.push(format!("{k}: ours {}, game {}", ov[0], gv[0]));
        }
    }
    (compared, bad)
}

fn check_version(ver: &str) {
    let v = Version::parse(ver).unwrap();
    let lines = load(ver);
    let mut failures = Vec::new();
    let mut leaf_total = 0;
    let mut by_label: HashMap<String, &Line> = HashMap::new();
    let mut covered: BTreeSet<(String, bool, String)> = BTreeSet::new();
    for l in &lines {
        let key = format!("{} {} {}", state_name(l.state), if l.serverbound { "c2s" } else { "s2c" }, l.label);
        by_label.insert(key.clone(), l);
        let lossy = LOSSY_IN_GAME.contains(&key.as_str());
        if l.status != "ok" && !(lossy && l.status == "noncanonical") {
            failures.push(format!("{key}: game says {}", l.status));
            continue;
        }
        let frame = unhex(&l.hex);
        match decode_debug_and_reencode(l.state, l.serverbound, v, &frame) {
            Err(e) => failures.push(format!("{key}: decode failed: {e}")),
            Ok((debug, re, name)) => {
                if name != l.name {
                    failures.push(format!("{key}: we call it {name}, game {}", l.name));
                }
                if re != frame {
                    failures.push(format!("{key}: re-encode differs\n   game {}\n   ours {}", l.hex, hex(&re)));
                }
                let (n, bad) = leaf_check(&debug, &l.dump);
                leaf_total += n;
                for b in bad {
                    failures.push(format!("{key}: field mismatch {b}\n   ours {debug}\n   game {}", l.dump));
                }
                covered.insert((state_name(l.state).to_owned(), l.serverbound, name.to_owned()));
            }
        }
    }
    // The generator must still produce exactly the frames the game canonicalised.
    let ss = samples(v);
    if ss.len() != lines.len() {
        failures.push(format!("{} samples but {} golden lines — rerun golden/regen.sh", ss.len(), lines.len()));
    }
    for s in &ss {
        let key = format!("{} {} {}", state_name(s.state), if s.serverbound { "c2s" } else { "s2c" }, s.label);
        match by_label.get(&key) {
            None => failures.push(format!("{key}: sample missing from golden file — rerun golden/regen.sh")),
            Some(l) if l.status == "ok" && l.hex != hex(&s.frame) => failures.push(format!("{key}: sample bytes drifted from golden\n   golden {}\n   sample {}", l.hex, hex(&s.frame))),
            _ => {}
        }
    }
    eprintln!("{ver}: {} golden frames, {} scalar fields cross-checked, {} packet types covered", lines.len(), leaf_total, covered.len());
    assert!(failures.is_empty(), "{ver}: {} failures:\n{}", failures.len(), failures.join("\n"));
    assert!(leaf_total > 300, "field cross-check found too few comparable fields");
}

#[test]
fn golden_26_1() {
    check_version("26.1.2");
}
#[test]
fn golden_26_2() {
    check_version("26.2");
}
#[test]
fn golden_26_3() {
    check_version("26.3");
}

/// Every packet that exists in a version must have at least one golden frame, except the
/// ones listed here.
#[test]
fn coverage() {
    use golem::version::*;
    let mut report = BTreeMap::new();
    for ver in ["26.1.2", "26.2", "26.3"] {
        let v = Version::parse(ver).unwrap();
        let have: BTreeSet<(String, bool, String)> = load(ver).iter().map(|l| (state_name(l.state).to_owned(), l.serverbound, l.name.clone())).collect();
        let mut missing = Vec::new();
        macro_rules! scan {
            ($ids:ident, $state:expr, $sb:expr) => {
                for (i, name) in $ids::NAMES.iter().enumerate() {
                    if $ids::IDS[v.idx()][i] >= 0 && !have.contains(&($state.to_owned(), $sb, (*name).to_owned())) {
                        missing.push(format!("{} {} {}", $state, if $sb { "c2s" } else { "s2c" }, name));
                    }
                }
            };
        }
        scan!(SbHandshake, "handshake", true);
        scan!(SbStatus, "status", true);
        scan!(CbStatus, "status", false);
        scan!(SbLogin, "login", true);
        scan!(CbLogin, "login", false);
        scan!(SbConfiguration, "configuration", true);
        scan!(CbConfiguration, "configuration", false);
        scan!(SbPlay, "play", true);
        scan!(CbPlay, "play", false);
        report.insert(ver, missing);
    }
    let allowed: &[&str] = &[];
    let mut bad = Vec::new();
    for (ver, missing) in &report {
        for m in missing {
            if !allowed.contains(&m.as_str()) {
                bad.push(format!("{ver}: {m}"));
            }
        }
    }
    assert!(bad.is_empty(), "packets without a golden frame:\n{}", bad.join("\n"));
}

/// Packets the game built with its own constructors from raw doubles: our encoders must
/// produce the same bytes from the same doubles (LpVec3 quantisation, block-hit float offsets).
#[test]
fn game_constructed_lossy_encodings() {
    use golem_proto::sb::{Interact, SbPlayPacket, UseItemOn};
    use golem_proto::types::{BlockHit, Direction, Hand, Vec3};
    use golem_proto::{BlockPos, Serverbound};
    let f = |h: &str| f64::from_bits(u64::from_str_radix(h, 16).unwrap());
    for ver in ["26.1.2", "26.2", "26.3"] {
        let v = Version::parse(ver).unwrap();
        let path = format!("{}/golden/{ver}.txt.constructed", env!("CARGO_MANIFEST_DIR"));
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
        let (mut n_interact, mut n_use) = (0, 0);
        for line in text.lines() {
            let p: Vec<&str> = line.split(' ').collect();
            let (packet, want) = match p[0] {
                "interact" => {
                    n_interact += 1;
                    let pk = Interact {
                        entity_id: p[1].parse().unwrap(),
                        hand: Hand::from_id(p[2].parse().unwrap()).unwrap(),
                        location: Vec3::new(f(p[3]), f(p[4]), f(p[5])),
                        using_secondary_action: p[6] == "true",
                    };
                    (SbPlayPacket::Interact(pk), p[7])
                }
                "use_item_on" => {
                    n_use += 1;
                    let pos = BlockPos::new(p[2].parse().unwrap(), p[3].parse().unwrap(), p[4].parse().unwrap());
                    let hit = BlockHit::from_location(pos, Direction::from_id(p[5].parse().unwrap()).unwrap(), [f(p[6]), f(p[7]), f(p[8])], p[9] == "true", p[10] == "true");
                    let pk = UseItemOn { hand: Hand::from_id(p[1].parse().unwrap()).unwrap(), block_hit: hit, sequence: p[11].parse().unwrap() };
                    (SbPlayPacket::UseItemOn(pk), p[12])
                }
                other => panic!("unknown line kind {other}"),
            };
            let mut w = Wr::new();
            Serverbound::Play(packet.clone()).encode(v, &mut w).unwrap();
            assert_eq!(hex(&w.buf), want, "{ver}: {line}\n{packet:?}");
        }
        assert!(n_interact >= 500 && n_use >= 250, "{ver}: constructed file too small");
    }
}
