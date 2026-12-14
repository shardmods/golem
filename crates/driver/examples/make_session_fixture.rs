//! Cut the clientbound side of a real session out of a lab tape, for the driver's integration
//! test (`tests/session.rs`): every frame from the login phase until 100 ticks after the client
//! sent `player_loaded`, zlib-compressed.
//!
//!     cargo run --release -p golem-driver --example make_session_fixture -- lab/tapes/26.2/idle-60s.tape crates/driver/tests/data/session-26.2.bin
//!
//! Format (after inflating): per frame `u8 state (2 login, 3 configuration, 4 play)`,
//! `u32 length (LE)`, the frame (packet id + body, uncompressed).

use flate2::write::ZlibEncoder;
use flate2::Compression;
use golem::tape::{Event, Proto, Tape};
use std::io::Write;

fn main() {
    let mut args = std::env::args().skip(1);
    let (src, dst) = (args.next().expect("tape"), args.next().expect("output"));
    let bytes = std::fs::read(&src).expect("read tape");
    let tape = Tape::new(&bytes).expect("tape");
    let v = golem::version::Version::V26_2;
    let loaded_id = golem::version::SbPlay::PlayerLoaded.id(v.idx()).expect("player_loaded");
    let mut out = Vec::new();
    let (mut frames, mut loaded_at, mut ticks, mut conn) = (0, None, 0u32, None);
    for rec in tape.records() {
        let Ok(rec) = rec else { break };
        match rec.event {
            Event::PacketIn(p) if conn.map_or(true, |c| c == p.conn) => {
                conn = Some(p.conn);
                let st = match p.proto {
                    Proto::Login => 2u8,
                    Proto::Configuration => 3,
                    Proto::Play => 4,
                    _ => continue,
                };
                out.push(st);
                out.extend_from_slice(&(p.frame.len() as u32).to_le_bytes());
                out.extend_from_slice(p.frame);
                frames += 1;
            }
            Event::PacketOut(p) if p.proto == Proto::Play && p.id() == Some(loaded_id) => loaded_at = Some(ticks),
            Event::TickStart { .. } => {
                ticks += 1;
                if loaded_at.is_some_and(|t| ticks > t + 100) {
                    break;
                }
            }
            _ => {}
        }
    }
    let mut z = ZlibEncoder::new(Vec::new(), Compression::best());
    z.write_all(&out).unwrap();
    let packed = z.finish().unwrap();
    std::fs::write(&dst, &packed).expect("write");
    println!("{frames} frames, {} bytes, {} compressed", out.len(), packed.len());
}
