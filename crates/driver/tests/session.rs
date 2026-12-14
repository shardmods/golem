//! The driver end to end with no network: a bot connects over a Unix socket pair to a scripted
//! server that replays the clientbound side of a real 26.2 session (login → configuration →
//! play, `tests/data/session-26.2.bin`, cut from a lab tape by `examples/make_session_fixture.rs`),
//! waits for the bot to spawn, sends `transfer`, and serves the reconnection on a second socket
//! pair: the new handshake must carry the transfer intent and the transfer's host and port, and
//! the same bot must spawn again.

use golem::net::{Inbound, Outbound};
use golem::version::{CbLogin, CbPlay, SbConfiguration, SbLogin, Version};
use golem_driver::bot::{Event, EV_LIFECYCLE};
use golem_driver::stream::{Connector, Stream};
use golem_driver::{BotConfig, FrameModel, Runtime, RuntimeConfig, SectionCompile};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const V: Version = Version::V26_2;

fn fixture() -> Vec<(u8, Vec<u8>)> {
    use flate2::read::ZlibDecoder;
    let mut raw = Vec::new();
    ZlibDecoder::new(&include_bytes!("data/session-26.2.bin")[..]).read_to_end(&mut raw).unwrap();
    let (mut out, mut p) = (Vec::new(), 0);
    while p < raw.len() {
        let st = raw[p];
        let n = u32::from_le_bytes(raw[p + 1..p + 5].try_into().unwrap()) as usize;
        out.push((st, raw[p + 5..p + 5 + n].to_vec()));
        p += 5 + n;
    }
    out
}

fn varint(b: &[u8], p: &mut usize) -> i32 {
    let (mut v, mut s) = (0i32, 0);
    loop {
        let x = b[*p];
        *p += 1;
        v |= ((x & 0x7f) as i32) << s;
        s += 7;
        if x & 0x80 == 0 {
            return v;
        }
    }
}
fn put_varint(out: &mut Vec<u8>, mut v: i32) {
    loop {
        let mut x = (v & 0x7f) as u8;
        v = ((v as u32) >> 7) as i32;
        if v != 0 {
            x |= 0x80;
        }
        out.push(x);
        if v == 0 {
            return;
        }
    }
}

#[derive(Debug, PartialEq)]
struct Handshake {
    protocol: i32,
    host: String,
    port: u16,
    intent: i32,
}

/// The server end of one connection.
struct Server {
    s: UnixStream,
    inb: Inbound,
    outb: Outbound,
    buf: Vec<u8>,
}

impl Server {
    fn new(s: UnixStream) -> Server {
        s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        Server { s, inb: Inbound::new(), outb: Outbound::new(), buf: vec![0; 1 << 16] }
    }
    /// Next serverbound frame; `None` when the client closed the connection.
    fn read(&mut self) -> Option<Vec<u8>> {
        loop {
            if let Some(f) = self.inb.next_frame().expect("bad frame from the bot") {
                return Some(f.to_vec());
            }
            let n = self.s.read(&mut self.buf).expect("read (timed out?)");
            if n == 0 {
                return None;
            }
            self.inb.feed(&self.buf[..n]);
        }
    }
    fn send(&mut self, frame: &[u8]) {
        let mut out = Vec::new();
        self.outb.write(frame, &mut out);
        self.s.write_all(&out).unwrap();
    }
    fn read_until(&mut self, id: i32) {
        loop {
            let f = self.read().expect("connection closed early");
            let mut p = 0;
            if varint(&f, &mut p) == id {
                return;
            }
        }
    }

    /// Handshake, then the recorded session up to play, as the protocol states require.
    fn serve_session(&mut self, frames: &[(u8, Vec<u8>)]) -> Handshake {
        let f = self.read().expect("handshake");
        let mut p = 0;
        assert_eq!(varint(&f, &mut p), 0, "intention packet");
        let protocol = varint(&f, &mut p);
        let n = varint(&f, &mut p) as usize;
        let host = String::from_utf8(f[p..p + n].to_vec()).unwrap();
        p += n;
        let port = u16::from_be_bytes([f[p], f[p + 1]]);
        p += 2;
        let intent = varint(&f, &mut p);
        let hello = self.read().expect("login hello");
        assert_eq!(hello[0] as i32, SbLogin::Hello.id(V.idx()).unwrap());

        let compression = CbLogin::LoginCompression.id(V.idx()).unwrap();
        let mut phase = 2;
        for (st, frame) in frames {
            if *st != phase {
                // The client must acknowledge each switch before the next state's packets.
                match (phase, *st) {
                    (2, 3) => self.read_until(SbLogin::LoginAcknowledged.id(V.idx()).unwrap()),
                    (3, 4) => self.read_until(SbConfiguration::FinishConfiguration.id(V.idx()).unwrap()),
                    _ => panic!("unexpected state change {phase} -> {st}"),
                }
                phase = *st;
            }
            self.send(frame);
            if *st == 2 && frame[0] as i32 == compression {
                let mut q = 1;
                let t = varint(frame, &mut q);
                self.outb.set_threshold(t);
                self.inb.set_threshold(t);
            }
        }
        Handshake { protocol, host, port, intent }
    }
}

#[test]
fn login_play_transfer() {
    let frames = fixture();
    // Two socket pairs: the first connection and the one after the transfer.
    let mut bot_ends = Vec::new();
    let mut server_ends = Vec::new();
    for _ in 0..2 {
        let (a, b) = UnixStream::pair().unwrap();
        a.set_nonblocking(true).unwrap();
        bot_ends.push(Stream::Unix(mio::net::UnixStream::from_std(a)));
        server_ends.push(b);
    }
    bot_ends.reverse();
    let bot_ends = Arc::new(Mutex::new(bot_ends));
    let connects = Arc::new(Mutex::new(Vec::new()));
    let (ends, log) = (bot_ends.clone(), connects.clone());
    let connector = Connector(Arc::new(move |addr| {
        log.lock().unwrap().push(addr);
        ends.lock().unwrap().pop().ok_or_else(|| std::io::Error::other("no more socket pairs"))
    }));

    let rt = Runtime::new(RuntimeConfig { shards: 1, blocklist: false, ..Default::default() }).unwrap();
    let events = rt.subscribe(EV_LIFECYCLE);
    let mut cfg = BotConfig::new("golem", "mc.test", 25570, V);
    cfg.addr = Some("127.0.0.1:25570".parse().unwrap());
    cfg.handshake_host = Some("mc.test".into());
    cfg.frame = Some(FrameModel::fast());
    cfg.connector = Some(connector);
    let _bot = rt.spawn(cfg).unwrap();

    let mut server_ends = server_ends.into_iter();
    let first = server_ends.next().unwrap();
    let second = server_ends.next().unwrap();
    let frames2 = frames.clone();
    let server = std::thread::spawn(move || {
        let mut s = Server::new(first);
        let h1 = s.serve_session(&frames2);
        (s, h1)
    });

    let wait_for = |want: &dyn Fn(&Event) -> bool, what: &str| {
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            if let Ok((_, ev)) = events.recv_timeout(Duration::from_millis(200)) {
                if want(&ev) {
                    return ev;
                }
                if let Event::Disconnected { reason } = &ev {
                    panic!("disconnected while waiting for {what}: {reason}");
                }
            }
        }
        panic!("timed out waiting for {what}");
    };
    wait_for(&|e| matches!(e, Event::Spawned), "the first spawn");
    let (mut s1, h1) = server.join().unwrap();
    assert_eq!(h1, Handshake { protocol: 776, host: "mc.test".into(), port: 25570, intent: 2 });

    // ClientboundTransferPacket(host, port)
    let mut t = Vec::new();
    put_varint(&mut t, CbPlay::Transfer.id(V.idx()).unwrap());
    put_varint(&mut t, 9);
    t.extend_from_slice(b"localhost");
    put_varint(&mut t, 25566);
    s1.send(&t);
    let ev = wait_for(&|e| matches!(e, Event::Transferring { .. }), "the transfer");
    assert!(matches!(ev, Event::Transferring { ref host, port: 25566 } if host == "localhost"));
    // The bot closes the first connection (anything still in flight is drained first).
    while s1.read().is_some() {}

    let server = std::thread::spawn(move || {
        let mut s = Server::new(second);
        let h2 = s.serve_session(&frames);
        (s, h2)
    });
    wait_for(&|e| matches!(e, Event::Spawned), "the spawn after the transfer");
    let (_s2, h2) = server.join().unwrap();
    // ClientIntent.TRANSFER = 3; the host is what the transfer named, resolved as vanilla does.
    assert_eq!(h2, Handshake { protocol: 776, host: "localhost".into(), port: 25566, intent: 3 });
    let addrs = connects.lock().unwrap().clone();
    assert_eq!(addrs.len(), 2);
    assert_eq!(addrs[1], "127.0.0.1:25566".parse().unwrap(), "localhost resolves to IPv4 first");
    rt.shutdown();
}

/// `player_loaded` waits for the modelled section compile in real time, whatever the frame rate:
/// a bot at 1 ms frames with a fixed 400 ms compile cannot spawn sooner than 400 ms after it
/// connected (the fixture's chunk arrives at once).
#[test]
fn section_compile_is_real_time() {
    let frames = fixture();
    let (a, b) = UnixStream::pair().unwrap();
    a.set_nonblocking(true).unwrap();
    let end = Arc::new(Mutex::new(Some(Stream::Unix(mio::net::UnixStream::from_std(a)))));
    let connector = Connector(Arc::new(move |_| end.lock().unwrap().take().ok_or_else(|| std::io::Error::other("one connection"))));
    let rt = Runtime::new(RuntimeConfig { shards: 1, blocklist: false, ..Default::default() }).unwrap();
    let events = rt.subscribe(EV_LIFECYCLE);
    let mut cfg = BotConfig::new("golem", "mc.test", 25570, V);
    cfg.addr = Some("127.0.0.1:25570".parse().unwrap());
    cfg.frame = Some(FrameModel::fast());
    cfg.section_compile = SectionCompile::Fixed { ms: 400 };
    cfg.connector = Some(connector);
    let t0 = Instant::now();
    let _bot = rt.spawn(cfg).unwrap();
    let server = std::thread::spawn(move || {
        let mut s = Server::new(b);
        s.serve_session(&frames);
        s
    });
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        assert!(Instant::now() < deadline, "no spawn");
        if let Ok((_, Event::Spawned)) = events.recv_timeout(Duration::from_millis(200)) {
            break;
        }
    }
    let took = t0.elapsed();
    assert!(took >= Duration::from_millis(400), "spawned after {took:?}");
    let _s = server.join().unwrap();
    rt.shutdown();
}
