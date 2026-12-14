//! Light golden replay: `crates/client/golden/java/igolden/GenLight.java` ran the real client's
//! light engine on packets from a server-side engine (`data/light_<ver>.bin.gz`); golem gets the
//! same packet frames through `Client::handle` and the same frames through
//! `Client::input(Frame)`, and must answer `getBrightness(BLOCK / SKY)` like the real client for
//! every position of the 64×64×64 volume after every step.
//!
//! Each 'C' record lists the volume's changes; the positions it names are compared at once, the
//! whole volume every [`FULL_EVERY`] records and at the end.
//!
//! `cargo test --release -p golem-client lighting::golden -- --nocapture`

use crate::client::{Client, Play};
use crate::input::InputEvent;
use crate::interact::golden::{ceil_log2, config, sim_ver};
use golem::data;
use golem_math::BlockPos;
use golem_proto::{State, Version};
use golem_world::Level;
use std::io::Read;

const X0: i32 = -32;
const Y0: i32 = 44;
const Z0: i32 = -32;
const N: i32 = 64;
const FULL_EVERY: usize = 8;

fn file(v: Version) -> std::path::PathBuf {
    let name = match v {
        Version::V26_1 => "26.1.2",
        Version::V26_2 => "26.2",
        Version::V26_3 => "26.3",
    };
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("data/light_{name}.bin.gz"))
}

fn pos_of(i: usize) -> BlockPos {
    let i = i as i32;
    BlockPos::new(X0 + i % N, Y0 + i / (N * N), Z0 + (i / N) % N)
}

fn golem_value(c: &Client, i: usize) -> u8 {
    let p = pos_of(i);
    ((c.interact.light.block(p) << 4) | c.interact.light.sky(p)) as u8
}

struct Rd<'a> {
    b: &'a [u8],
    at: usize,
}

impl Rd<'_> {
    fn u8(&mut self) -> u8 {
        self.at += 1;
        self.b[self.at - 1]
    }
    fn u32(&mut self) -> u32 {
        let v = u32::from_be_bytes(self.b[self.at..self.at + 4].try_into().unwrap());
        self.at += 4;
        v
    }
    fn varint(&mut self) -> u32 {
        let mut v = 0u32;
        for shift in (0..35).step_by(7) {
            let b = self.u8();
            v |= ((b & 0x7f) as u32) << shift;
            if b & 0x80 == 0 {
                break;
            }
        }
        v
    }
    fn bytes(&mut self, n: usize) -> &[u8] {
        self.at += n;
        &self.b[self.at - n..self.at]
    }
}

/// Replays one version; returns (packets, checks, compared values) or the first mismatch.
fn replay(v: Version) -> Result<(usize, usize, u64), String> {
    let mut raw = Vec::new();
    let f = std::fs::File::open(file(v)).map_err(|e| format!("{}: {e}", file(v).display()))?;
    flate2::read::GzDecoder::new(f).read_to_end(&mut raw).map_err(|e| e.to_string())?;
    let mut r = Rd { b: &raw, at: 0 };
    if r.bytes(11) != b"GOLEMLIGHT1" {
        return Err("bad magic".into());
    }
    let d = data::get(v);
    let mut c = Client::new(config(v));
    c.state = State::Play;
    let air = d.default_state("minecraft:air").unwrap_or(0) as u16;
    let void_air = d.default_state("minecraft:void_air").unwrap_or(air as u32) as u16;
    let level = Level::new(-64, 384, ceil_log2(d.states().len()), 0, air, void_air);
    c.play = Some(Play::for_tests(level, golem_sim::LocalPlayer::new(sim_ver(v))));
    let mut expected = vec![0u8; (N * N * N) as usize];
    let (mut packets, mut checks, mut compared) = (0usize, 0usize, 0u64);
    let mut last_full = 0usize;
    loop {
        match r.u8() {
            b'P' => {
                let n = r.u32() as usize;
                let frame = r.bytes(n).to_vec();
                let before = c.decode_errors;
                c.handle(&frame);
                if c.decode_errors != before {
                    return Err(format!("packet {packets}: decode error {:?}", c.last_decode_error));
                }
                packets += 1;
            }
            b'F' => {
                c.input(&InputEvent::Frame);
            }
            b'C' => {
                let n = r.u32() as usize;
                let mut i = usize::MAX;
                for _ in 0..n {
                    i = i.wrapping_add(r.varint() as usize);
                    let val = r.u8();
                    expected[i] = val;
                    let got = golem_value(&c, i);
                    compared += 1;
                    if got != val {
                        return Err(format!("check {checks} (after {packets} packets): {:?} block/sky vanilla {}/{} golem {}/{}", pos_of(i), val >> 4, val & 15, got >> 4, got & 15));
                    }
                }
                if checks % FULL_EVERY == 0 {
                    for (i, &val) in expected.iter().enumerate() {
                        let got = golem_value(&c, i);
                        compared += 1;
                        if got != val {
                            return Err(format!(
                                "full check at {checks} (after {packets} packets; last full check {last_full} was clean): {:?} block/sky vanilla {}/{} golem {}/{}",
                                pos_of(i),
                                val >> 4,
                                val & 15,
                                got >> 4,
                                got & 15
                            ));
                        }
                    }
                    last_full = checks;
                }
                checks += 1;
            }
            b'E' => break,
            x => return Err(format!("bad record {x}")),
        }
    }
    for (i, &val) in expected.iter().enumerate() {
        let got = golem_value(&c, i);
        compared += 1;
        if got != val {
            return Err(format!("final check: {:?} block/sky vanilla {}/{} golem {}/{}", pos_of(i), val >> 4, val & 15, got >> 4, got & 15));
        }
    }
    Ok((packets, checks, compared))
}

#[test]
fn light_goldens() {
    let mut failed = Vec::new();
    for v in [Version::V26_1, Version::V26_2, Version::V26_3] {
        match replay(v) {
            Ok((p, c, n)) => eprintln!("light golden {v:?}: {p} packets, {c} checks, {n} values compared: all match"),
            Err(e) => {
                eprintln!("light golden {v:?}: {e}");
                failed.push(v);
            }
        }
    }
    assert!(failed.is_empty(), "light goldens fail on {failed:?}");
}
