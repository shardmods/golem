//! Logs into a running (offline-mode) server with golem-proto's own codecs, completes
//! configuration, stays connected for a while and audits every received frame
//! (strict decode + byte-identical re-encode + chunk section walk).
//!
//!   cargo run -p golem-proto --release --example live_session -- <version> <host:port> [seconds] [name]
use golem::net::{Inbound, Outbound};
use golem_proto::audit::{audit_frame_cx, Context, Report};
use golem_proto::cb::{CbConfigurationPacket as CC, CbLoginPacket as CL, CbPlayPacket as CP};
use golem_proto::sb::{self, SbConfigurationPacket as SC, SbHandshakePacket as SH, SbLoginPacket as SL, SbPlayPacket as SP};
use golem_proto::types::*;
use golem_proto::{decode_clientbound, Clientbound, Serverbound, State, Version, Wr};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

struct Conn {
    sock: TcpStream,
    out: Outbound,
    v: Version,
    sent: std::collections::BTreeMap<&'static str, u64>,
}
impl Conn {
    fn send(&mut self, p: Serverbound) {
        let mut w = Wr::new();
        p.encode(self.v, &mut w).expect("encode");
        let mut wire = Vec::new();
        self.out.write(&w.buf, &mut wire);
        self.sock.write_all(&wire).expect("socket write");
        *self.sent.entry(p.name()).or_default() += 1;
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("usage: live_session <26.1.2|26.2|26.3> <host:port> [seconds] [name]");
        std::process::exit(2);
    }
    let v = Version::parse(&args[1]).expect("unknown version");
    let addr = &args[2];
    let seconds: u64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(30);
    let name = args.get(4).cloned().unwrap_or_else(|| "GolemProbe".to_owned());
    let (host, port) = addr.rsplit_once(':').expect("host:port");
    let sock = TcpStream::connect(addr).expect("connect");
    sock.set_nodelay(true).ok();
    sock.set_read_timeout(Some(Duration::from_millis(50))).ok();
    let mut c = Conn { sock, out: Outbound::new(), v, sent: Default::default() };
    let mut inb = Inbound::new();
    let mut state = State::Login;
    let mut rep = Report { version: Some(v), ..Default::default() };
    let mut cx = Context::default();

    c.send(Serverbound::Handshake(SH::Intention(sb::Intention { protocol_version: v.protocol(), host_name: host.to_owned(), port: port.parse().unwrap(), intention: sb::ClientIntent::Login })));
    c.send(Serverbound::Login(SL::Hello(sb::Hello { name: name.clone(), profile_id: 0 })));

    let start = Instant::now();
    let mut buf = vec![0u8; 1 << 16];
    let mut disconnected: Option<String> = None;
    let mut entered_play_at: Option<Instant> = None;
    let mut loaded_sent = false;
    let mut last_tick = Instant::now();
    'outer: while start.elapsed() < Duration::from_secs(seconds) {
        match c.sock.read(&mut buf) {
            Ok(0) => {
                disconnected = Some("server closed the connection".into());
                break;
            }
            Ok(n) => inb.feed(&buf[..n]),
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(e) => {
                disconnected = Some(format!("socket error: {e}"));
                break;
            }
        }
        loop {
            let frame = match inb.next_frame() {
                Ok(Some(f)) => f.to_vec(),
                Ok(None) => break,
                Err(e) => {
                    disconnected = Some(format!("framing error: {e}"));
                    break 'outer;
                }
            };
            rep.frames += 1;
            let st = state;
            // Audit (strict decode, re-encode, chunk walk).
            let pname = match decode_clientbound(st, v, &frame) {
                Ok(p) => p.name().to_owned(),
                Err(_) => format!("id {:#04x}", frame.first().copied().unwrap_or(0)),
            };
            let t = rep.packets.entry((false, golem_proto::samples::state_name(st), pname)).or_default();
            t.bytes += frame.len() as u64;
            match audit_frame_cx(false, st, v, &frame, &mut cx) {
                Ok(()) => t.ok += 1,
                Err(e) => {
                    if e.starts_with("reencode") {
                        t.reencode_differs += 1;
                    } else {
                        t.decode_failed += 1;
                    }
                    if t.examples.len() < 3 {
                        let head: String = frame.iter().take(48).map(|b| format!("{b:02x}")).collect();
                        t.examples.push(format!("{e} [{head}…]"));
                    }
                }
            }
            // React like a (very passive) client.
            let Ok(p) = decode_clientbound(st, v, &frame) else { continue };
            match p {
                Clientbound::Login(CL::LoginCompression(p)) => {
                    inb.set_threshold(p.compression_threshold);
                    c.out.set_threshold(p.compression_threshold);
                }
                Clientbound::Login(CL::Hello(_)) => {
                    disconnected = Some("server wants encryption (online mode); this probe only does offline mode".into());
                    break 'outer;
                }
                Clientbound::Login(CL::LoginDisconnect(p)) => {
                    disconnected = Some(format!("login disconnect: {}", p.reason_json));
                    break 'outer;
                }
                Clientbound::Login(CL::LoginFinished(_)) => {
                    c.send(Serverbound::Login(SL::LoginAcknowledged(sb::LoginAcknowledged {})));
                    state = State::Configuration;
                    c.send(Serverbound::Configuration(SC::CustomPayload(sb::CustomPayload::Brand("vanilla".into()))));
                    c.send(Serverbound::Configuration(SC::ClientInformation(sb::ClientInformationPacket {
                        information: ClientInformation {
                            language: "en_us".into(),
                            view_distance: 8,
                            chat_visibility: ChatVisibility::Full,
                            chat_colors: true,
                            model_customisation: 0x7f,
                            main_hand: HumanoidArm::Right,
                            text_filtering_enabled: false,
                            allows_listing: true,
                            particle_status: ParticleStatus::All,
                        },
                    })));
                }
                Clientbound::Login(CL::CustomQuery(q)) => c.send(Serverbound::Login(SL::CustomQueryAnswer(sb::CustomQueryAnswer { transaction_id: q.transaction_id, payload: None }))),
                Clientbound::Configuration(CC::SelectKnownPacks(p)) => c.send(Serverbound::Configuration(SC::SelectKnownPacks(sb::SelectKnownPacks { known_packs: p.known_packs }))),
                Clientbound::Configuration(CC::KeepAlive(p)) => c.send(Serverbound::Configuration(SC::KeepAlive(sb::KeepAlive { id: p.id }))),
                Clientbound::Configuration(CC::Ping(p)) => c.send(Serverbound::Configuration(SC::Pong(sb::Pong { id: p.id }))),
                Clientbound::Configuration(CC::CodeOfConduct(_)) => c.send(Serverbound::Configuration(SC::AcceptCodeOfConduct(sb::AcceptCodeOfConduct {}))),
                Clientbound::Configuration(CC::FinishConfiguration(_)) => {
                    c.send(Serverbound::Configuration(SC::FinishConfiguration(sb::FinishConfiguration {})));
                    state = State::Play;
                    entered_play_at = Some(Instant::now());
                }
                Clientbound::Configuration(CC::Disconnect(p)) | Clientbound::Play(CP::Disconnect(p)) => {
                    disconnected = Some(format!("disconnect: {:?}", p.reason));
                    break 'outer;
                }
                Clientbound::Play(CP::KeepAlive(p)) => c.send(Serverbound::Play(SP::KeepAlive(sb::KeepAlive { id: p.id }))),
                Clientbound::Play(CP::Ping(p)) => c.send(Serverbound::Play(SP::Pong(sb::Pong { id: p.id }))),
                Clientbound::Play(CP::ChunkBatchFinished(_)) => c.send(Serverbound::Play(SP::ChunkBatchReceived(sb::ChunkBatchReceived { desired_chunks_per_tick: 25.0 }))),
                Clientbound::Play(CP::PlayerPosition(p)) => {
                    let pos = &p.change.position;
                    c.send(Serverbound::Play(SP::AcceptTeleportation(sb::AcceptTeleportation { id: p.id, x: pos.x, y: pos.y, z: pos.z, y_rot: p.change.y_rot, x_rot: p.change.x_rot })));
                    c.send(Serverbound::Play(SP::MovePlayerPosRot(sb::MovePlayerPosRot { x: pos.x, y: pos.y, z: pos.z, y_rot: p.change.y_rot, x_rot: p.change.x_rot, flags: 0 })));
                    if !loaded_sent {
                        loaded_sent = true;
                        c.send(Serverbound::Play(SP::PlayerLoaded(sb::PlayerLoaded {})));
                    }
                }
                Clientbound::Play(CP::StartConfiguration(_)) => {
                    c.send(Serverbound::Play(SP::ConfigurationAcknowledged(sb::ConfigurationAcknowledged {})));
                    state = State::Configuration;
                }
                _ => {}
            }
        }
        if state == State::Play && last_tick.elapsed() >= Duration::from_millis(50) {
            last_tick = Instant::now();
            c.send(Serverbound::Play(SP::ClientTickEnd(sb::ClientTickEnd {})));
        }
    }
    rep.sections_walked = cx.sections_walked;
    println!("== live session {} against {addr} as {name} ==", v.name());
    rep.print(&mut std::io::stdout()).unwrap();
    println!("sent: {:?}", c.sent);
    println!("biome registry entries: {}", cx.biome_count);
    match (&disconnected, entered_play_at) {
        (None, Some(t)) => println!("RESULT: stayed connected in play for {:.1}s, {} failures", t.elapsed().as_secs_f32(), rep.failures()),
        (Some(why), Some(t)) => println!("RESULT: DISCONNECTED after {:.1}s in play: {why}; {} failures", t.elapsed().as_secs_f32(), rep.failures()),
        (why, None) => println!("RESULT: never reached play: {}", why.clone().unwrap_or_else(|| "timeout".into())),
    }
    if rep.failures() > 0 || disconnected.is_some() || entered_play_at.is_none() {
        std::process::exit(1);
    }
}
