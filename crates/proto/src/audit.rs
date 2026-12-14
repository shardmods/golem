//! Decode audit over recorded real traffic (tapes): every frame must decode with exact
//! consumption, and every frame we can encode must re-encode to the recorded bytes.

use crate::{decode_clientbound, decode_serverbound, State, Version, Wr};
use golem::tape::{Event, Proto, Tape};
use std::collections::BTreeMap;

#[derive(Default, Clone, Debug)]
pub struct Tally {
    pub ok: u64,
    pub decode_failed: u64,
    pub reencode_differs: u64,
    pub bytes: u64,
    /// First few failure messages.
    pub examples: Vec<String>,
}

/// Per (direction, state, packet name) results.
#[derive(Default, Clone, Debug)]
pub struct Report {
    pub version: Option<Version>,
    pub packets: BTreeMap<(bool, &'static str, String), Tally>,
    pub frames: u64,
    pub skipped_unknown_state: u64,
    /// Chunk sections whose paletted containers were walked and unpacked.
    pub sections_walked: u64,
}

impl Report {
    pub fn failures(&self) -> u64 {
        self.packets.values().map(|t| t.decode_failed + t.reencode_differs).sum()
    }
    pub fn merge(&mut self, other: &Report) {
        self.frames += other.frames;
        self.skipped_unknown_state += other.skipped_unknown_state;
        self.sections_walked += other.sections_walked;
        for (k, t) in &other.packets {
            let e = self.packets.entry(k.clone()).or_default();
            e.ok += t.ok;
            e.decode_failed += t.decode_failed;
            e.reencode_differs += t.reencode_differs;
            e.bytes += t.bytes;
            for x in &t.examples {
                if e.examples.len() < 3 {
                    e.examples.push(x.clone());
                }
            }
        }
    }
    pub fn print(&self, out: &mut dyn std::io::Write) -> std::io::Result<()> {
        writeln!(out, "{:<4} {:<14} {:<44} {:>8} {:>6} {:>6} {:>11}", "dir", "state", "packet", "ok", "fail", "diff", "bytes")?;
        for ((sb, state, name), t) in &self.packets {
            writeln!(out, "{:<4} {:<14} {:<44} {:>8} {:>6} {:>6} {:>11}", if *sb { "c2s" } else { "s2c" }, state, name, t.ok, t.decode_failed, t.reencode_differs, t.bytes)?;
            for e in &t.examples {
                writeln!(out, "       ! {e}")?;
            }
        }
        let ok: u64 = self.packets.values().map(|t| t.ok).sum();
        writeln!(out, "frames {}  ok {}  failures {}  packet types {}  chunk sections walked {}", self.frames, ok, self.failures(), self.packets.len(), self.sections_walked)
    }
}

fn state_of(p: Proto) -> Option<State> {
    Some(match p {
        Proto::Handshake => State::Handshake,
        Proto::Status => State::Status,
        Proto::Login => State::Login,
        Proto::Configuration => State::Configuration,
        Proto::Play => State::Play,
        Proto::Unknown => return None,
    })
}

fn packet_name(sb: bool, state: State, v: Version, frame: &[u8]) -> String {
    use golem::version::*;
    let id = golem::wire::Rd::new(frame).varint().unwrap_or(-1);
    let i = v.idx();
    let n = match (sb, state) {
        (true, State::Handshake) => SbHandshake::from_id(i, id).map(|k| k.name()),
        (true, State::Status) => SbStatus::from_id(i, id).map(|k| k.name()),
        (true, State::Login) => SbLogin::from_id(i, id).map(|k| k.name()),
        (true, State::Configuration) => SbConfiguration::from_id(i, id).map(|k| k.name()),
        (true, State::Play) => SbPlay::from_id(i, id).map(|k| k.name()),
        (false, State::Handshake) => None,
        (false, State::Status) => CbStatus::from_id(i, id).map(|k| k.name()),
        (false, State::Login) => CbLogin::from_id(i, id).map(|k| k.name()),
        (false, State::Configuration) => CbConfiguration::from_id(i, id).map(|k| k.name()),
        (false, State::Play) => CbPlay::from_id(i, id).map(|k| k.name()),
    };
    n.map(|s| s.to_owned()).unwrap_or_else(|| format!("unknown id {id:#x}"))
}

/// Per-connection context the audit learns from the stream itself.
#[derive(Default, Clone, Debug)]
pub struct Context {
    /// Entries of the synced `minecraft:worldgen/biome` registry (0 = not seen).
    pub biome_count: usize,
    /// Chunk sections walked successfully.
    pub sections_walked: u64,
}

/// Walk every section of a chunk packet: the buffer must split into whole sections exactly.
fn check_chunk(p: &crate::cb::LevelChunkWithLight, v: Version, cx: &mut Context) -> Result<(), String> {
    if cx.biome_count == 0 {
        return Ok(());
    }
    let layout = crate::cb::chunk::PaletteLayout::vanilla(v, cx.biome_count);
    let mut it = p.sections(layout);
    let mut n = 0;
    let mut scratch = [0i32; 4096];
    for s in it.by_ref() {
        let s = s.map_err(|e| format!("decode: chunk section {n}: {e}"))?;
        // Exercise the unpacker and sanity-check ids against the registry sizes.
        s.states.unpack(&mut scratch);
        if scratch.iter().any(|id| *id < 0 || *id as usize >= crate::cb::chunk::VANILLA_BLOCK_STATE_COUNT[v.idx()]) {
            return Err(format!("decode: chunk section {n}: block state id out of range"));
        }
        s.biomes.unpack(&mut scratch[..64]);
        if scratch[..64].iter().any(|id| *id < 0 || *id as usize >= cx.biome_count) {
            return Err(format!("decode: chunk section {n}: biome id out of range"));
        }
        n += 1;
    }
    if it.remaining() != 0 {
        return Err(format!("decode: chunk buffer has {} bytes after {n} sections", it.remaining()));
    }
    if p.block_entities().count() != p.block_entity_count() {
        return Err("decode: chunk block entities".into());
    }
    cx.sections_walked += n;
    Ok(())
}

/// Audit one frame; `Ok` or a failure description (`decode: ...` / `reencode: ...`).
pub fn audit_frame(sb: bool, state: State, v: Version, frame: &[u8]) -> Result<(), String> {
    audit_frame_cx(sb, state, v, frame, &mut Context::default())
}

/// Like [`audit_frame`], additionally walking chunk sections once the biome registry is known.
pub fn audit_frame_cx(sb: bool, state: State, v: Version, frame: &[u8], cx: &mut Context) -> Result<(), String> {
    let mut w = Wr::new();
    if sb {
        let p = decode_serverbound(state, v, frame).map_err(|e| format!("decode: {e}"))?;
        p.encode(v, &mut w).map_err(|e| format!("decode: cannot re-encode: {e}"))?;
    } else {
        let p = decode_clientbound(state, v, frame).map_err(|e| format!("decode: {e}"))?;
        p.encode(v, &mut w).map_err(|e| format!("decode: cannot re-encode: {e}"))?;
        match &p {
            crate::Clientbound::Configuration(crate::cb::CbConfigurationPacket::RegistryData(d)) if d.registry == "minecraft:worldgen/biome" => {
                cx.biome_count = d.entries.len();
            }
            crate::Clientbound::Play(crate::cb::CbPlayPacket::LevelChunkWithLight(c)) => check_chunk(c, v, cx)?,
            _ => {}
        }
    }
    if w.buf != frame {
        let at = w.buf.iter().zip(frame).position(|(a, b)| a != b).unwrap_or(w.buf.len().min(frame.len()));
        return Err(format!("reencode: differs at byte {at} (recorded {} bytes, ours {})", frame.len(), w.buf.len()));
    }
    Ok(())
}

/// Audit every packet of a tape. `version` overrides the tape's own protocol metadata.
pub fn audit_tape(bytes: &[u8], version: Option<Version>) -> Result<Report, String> {
    let tape = Tape::new(bytes).map_err(|e| e.to_string())?;
    let v = version
        .or_else(|| tape.meta().and_then(|m| m.protocol()).and_then(Version::from_protocol))
        .ok_or("tape has no (supported) protocol version")?;
    let mut rep = Report { version: Some(v), ..Default::default() };
    let mut cx = Context::default();
    for rec in tape.records() {
        let rec = rec.map_err(|e| e.to_string())?;
        let (sb, proto, frame) = match rec.event {
            Event::PacketIn(p) => (false, p.proto, p.frame),
            Event::PacketOut(p) => (true, p.proto, p.frame),
            _ => continue,
        };
        rep.frames += 1;
        let Some(state) = state_of(proto) else {
            rep.skipped_unknown_state += 1;
            continue;
        };
        let name = packet_name(sb, state, v, frame);
        let t = rep.packets.entry((sb, crate::samples::state_name(state), name)).or_default();
        t.bytes += frame.len() as u64;
        match audit_frame_cx(sb, state, v, frame, &mut cx) {
            Ok(()) => t.ok += 1,
            Err(e) => {
                if e.starts_with("reencode") {
                    t.reencode_differs += 1;
                } else {
                    t.decode_failed += 1;
                }
                if t.examples.len() < 3 {
                    t.examples.push(format!("@{} {e}", rec.offset));
                }
            }
        }
    }
    rep.sections_walked = cx.sections_walked;
    Ok(rep)
}
