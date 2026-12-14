//! Online-mode login self-test against a real vanilla server (crates/client/tools/online_selftest.py
//! starts one with `online-mode=true`). No Mojang account is involved:
//!
//!   online_selftest <port> fail  — the driver reports a failed session join: golem must disconnect
//!                                  with that reason and never send `ServerboundKeyPacket`.
//!   online_selftest <port> ok    — the driver pretends the join worked: golem sends the key packet,
//!                                  both directions switch to AES/CFB8, and the server's next packet
//!                                  (its rejection, since nobody really joined) must decrypt and
//!                                  decode as `login_disconnect`.
//!
//! Prints one line per step and `RESULT ...` at the end; exit code 0 on the expected outcome.

use golem::net::{Inbound, Outbound};
use golem_client::{Client, Config, NetEvent};
use golem_proto::types::{ChatVisibility, ClientInformation, HumanoidArm, ParticleStatus};
use golem_proto::Version;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let port: u16 = args.get(1).and_then(|p| p.parse().ok()).expect("usage: online_selftest <port> fail|ok");
    let ok = args.get(2).map(|s| s == "ok").unwrap_or(false);
    let v = match args.get(3).map(|s| s.as_str()) {
        Some("26.1.2") => Version::V26_1,
        Some("26.3") => Version::V26_3,
        _ => Version::V26_2,
    };
    let information = ClientInformation {
        language: "en_us".into(),
        view_distance: 8,
        chat_visibility: ChatVisibility::Full,
        chat_colors: true,
        model_customisation: 0x7f,
        main_hand: HumanoidArm::Right,
        text_filtering_enabled: false,
        allows_listing: true,
        particle_status: ParticleStatus::All,
    };
    let mut c = Client::new(Config {
        version: v,
        host: "127.0.0.1".into(),
        port,
        name: "golem".into(),
        uuid: 0xb2a2b2f813ef367c8aa77e6a37f8254c,
        brand: "vanilla".into(),
        information,
        sensitivity: 0.5,
        invert_mouse_x: false,
        invert_mouse_y: false,
        auto_jump: false,
        sprint_window: 7,
    });
    let mut sock = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    sock.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    sock.set_nodelay(true).unwrap();
    let (mut inb, mut outb) = (Inbound::new(), Outbound::new());
    c.set_time_nanos(0);
    c.start();
    let mut sent_key = false;
    let mut encrypted = false;
    let flush = |c: &mut Client, outb: &mut Outbound, sock: &mut TcpStream, sent_key: &mut bool| {
        while let Some(f) = c.pop_out() {
            if c.state() == golem_proto::State::Login && f.first() == Some(&0x01) {
                *sent_key = true; // login id 1 = key
            }
            let mut buf = Vec::new();
            outb.write(&f, &mut buf);
            sock.write_all(&buf).unwrap();
        }
    };
    flush(&mut c, &mut outb, &mut sock, &mut sent_key);
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = match sock.read(&mut buf) {
            Ok(0) => {
                println!("RESULT socket closed by the server (key sent: {sent_key}, encrypted: {encrypted})");
                std::process::exit(if ok { 1 } else { 1 });
            }
            Ok(n) => n,
            Err(e) => {
                println!("RESULT read error {e}");
                std::process::exit(1);
            }
        };
        inb.feed(&buf[..n]);
        loop {
            let frame = match inb.next_frame() {
                Ok(Some(f)) => f.to_vec(),
                Ok(None) => break,
                Err(e) => {
                    println!("RESULT undecodable frame: {e:?} (encrypted: {encrypted})");
                    std::process::exit(1);
                }
            };
            let state = c.state();
            println!("in  {state:?} id=0x{:02x} {} bytes", frame[0], frame.len());
            c.handle(&frame);
            flush(&mut c, &mut outb, &mut sock, &mut sent_key);
            for ev in std::mem::take(&mut c.net_events) {
                match ev {
                    NetEvent::SetCompression(t) => {
                        inb.set_threshold(t);
                        outb.set_threshold(t);
                    }
                    NetEvent::JoinSession { server_hash } => {
                        println!("JoinSession serverId hash {server_hash}");
                        if ok {
                            c.session_joined(Ok(()));
                        } else {
                            c.session_joined(Err("Invalid session (Try restarting your game and the launcher)".into()));
                        }
                        // the key packet first, in plaintext; then the cipher
                        flush(&mut c, &mut outb, &mut sock, &mut sent_key);
                        for ev in std::mem::take(&mut c.net_events) {
                            match ev {
                                NetEvent::EnableEncryption { secret } => {
                                    inb.set_key(&secret);
                                    outb.set_key(&secret);
                                    encrypted = true;
                                    println!("encryption on (key packet sent: {sent_key})");
                                }
                                NetEvent::Disconnected(why) => {
                                    let good = !ok && !sent_key;
                                    println!("RESULT {} golem disconnected itself: {why} (key sent: {sent_key})", if good { "PASS" } else { "FAIL" });
                                    std::process::exit(if good { 0 } else { 1 });
                                }
                                other => println!("event {other:?}"),
                            }
                        }
                    }
                    NetEvent::Disconnected(why) => {
                        let good = ok && encrypted && sent_key && state == golem_proto::State::Login;
                        println!("RESULT {} server sent login_disconnect, decrypted: {why}", if good { "PASS" } else { "FAIL" });
                        std::process::exit(if good { 0 } else { 1 });
                    }
                    other => println!("event {other:?}"),
                }
            }
        }
    }
}
