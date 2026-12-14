//! Reader for tapes recorded from the real vanilla client (`recorder/`, format in `recorder/TAPE.md`).
//!
//! A tape is the ground truth golem is verified against: every clientbound packet at the moment the
//! vanilla main thread handled it, every serverbound packet at the moment vanilla sent it, the tick
//! and frame boundaries, and every input the client consumed, all in the order they happened.
//!
//! The reader is zero-copy: every `&'a [u8]` / `&'a str` in an event borrows from the tape bytes.
//!
//! ```ignore
//! let bytes = std::fs::read("lab/tapes/26.2/walk.tape")?;
//! for rec in golem::tape::Tape::new(&bytes)?.records() {
//!     let rec = rec?;
//!     if let golem::tape::Event::PacketOut(p) = rec.event { println!("{} {:?}", rec.nanos, p.id()); }
//! }
//! ```

use std::fmt;

pub const MAGIC: &[u8; 8] = b"GOLEMTP1";

pub mod tag {
    pub const META: u64 = 0;
    pub const FRAME_START: u64 = 1;
    pub const TICK_START: u64 = 2;
    pub const TICK_END: u64 = 3;
    pub const PACKET_IN: u64 = 4;
    pub const PACKET_OUT: u64 = 5;
    pub const INPUT: u64 = 6;
    pub const STATE: u64 = 7;
    pub const GUI: u64 = 8;
    pub const NOTE: u64 = 9;
    pub const END: u64 = 10;
    pub const MARK: u64 = 11;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TapeError {
    BadMagic,
    /// The tape ends inside a record (the client was killed mid-write). Everything before is valid.
    Truncated { offset: usize },
    /// A record's body does not match TAPE.md.
    Malformed { offset: usize, tag: u64, what: &'static str },
}

impl fmt::Display for TapeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TapeError::BadMagic => write!(f, "not a golem tape (bad magic)"),
            TapeError::Truncated { offset } => write!(f, "tape truncated inside the record at byte {offset}"),
            TapeError::Malformed { offset, tag, what } => write!(f, "malformed record (tag {tag}) at byte {offset}: {what}"),
        }
    }
}
impl std::error::Error for TapeError {}

/// Little-endian cursor with LEB128 varints (the tape's own encoding, not Minecraft's).
#[derive(Clone, Copy)]
struct Cur<'a> {
    b: &'a [u8],
}

type R<T> = Result<T, &'static str>;

impl<'a> Cur<'a> {
    #[inline]
    fn take(&mut self, n: usize) -> R<&'a [u8]> {
        if self.b.len() < n {
            return Err("unexpected end of record");
        }
        let (a, rest) = self.b.split_at(n);
        self.b = rest;
        Ok(a)
    }
    #[inline]
    fn u8(&mut self) -> R<u8> {
        Ok(self.take(1)?[0])
    }
    #[inline]
    fn bool(&mut self) -> R<bool> {
        Ok(self.u8()? != 0)
    }
    #[inline]
    fn varint(&mut self) -> R<u64> {
        let mut v = 0u64;
        let mut shift = 0;
        loop {
            let byte = self.u8()?;
            v |= ((byte & 0x7f) as u64) << shift;
            if byte & 0x80 == 0 {
                return Ok(v);
            }
            shift += 7;
            if shift > 63 {
                return Err("varint too long");
            }
        }
    }
    #[inline]
    fn zigzag(&mut self) -> R<i64> {
        let v = self.varint()?;
        Ok(((v >> 1) as i64) ^ -((v & 1) as i64))
    }
    #[inline]
    fn u32(&mut self) -> R<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    #[inline]
    fn u64(&mut self) -> R<u64> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    #[inline]
    fn f64(&mut self) -> R<f64> {
        Ok(f64::from_bits(self.u64()?))
    }
    #[inline]
    fn f32(&mut self) -> R<f32> {
        Ok(f32::from_bits(self.u32()?))
    }
    #[inline]
    fn str(&mut self) -> R<&'a str> {
        let n = self.varint()? as usize;
        std::str::from_utf8(self.take(n)?).map_err(|_| "invalid utf-8")
    }
    #[inline]
    fn vec3(&mut self) -> R<[f64; 3]> {
        Ok([self.f64()?, self.f64()?, self.f64()?])
    }
}

/// Connection protocol state a packet was sent or handled in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum Proto {
    Handshake = 0,
    Status = 1,
    Login = 2,
    Configuration = 3,
    Play = 4,
    Unknown = 255,
}

impl Proto {
    fn from(b: u8) -> Proto {
        match b {
            0 => Proto::Handshake,
            1 => Proto::Status,
            2 => Proto::Login,
            3 => Proto::Configuration,
            4 => Proto::Play,
            _ => Proto::Unknown,
        }
    }
}

/// A list of strings stored inline in a record; iterate to read them.
#[derive(Clone, Copy)]
pub struct Strs<'a> {
    n: u64,
    cur: Cur<'a>,
}

impl<'a> Strs<'a> {
    fn read(c: &mut Cur<'a>) -> R<Strs<'a>> {
        let n = c.varint()?;
        let start = *c;
        for _ in 0..n {
            c.str()?;
        }
        Ok(Strs { n, cur: start })
    }
    pub fn len(&self) -> usize {
        self.n as usize
    }
    pub fn is_empty(&self) -> bool {
        self.n == 0
    }
    pub fn contains(&self, s: &str) -> bool {
        self.into_iter().any(|x| x == s)
    }
}

impl<'a> Iterator for Strs<'a> {
    type Item = &'a str;
    fn next(&mut self) -> Option<&'a str> {
        if self.n == 0 {
            return None;
        }
        self.n -= 1;
        self.cur.str().ok()
    }
}

impl fmt::Debug for Strs<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(*self).finish()
    }
}

/// Header: key/value pairs (game version, protocol, options, key bindings, the script...).
#[derive(Clone, Copy)]
pub struct Meta<'a> {
    n: u64,
    cur: Cur<'a>,
}

impl<'a> Meta<'a> {
    pub fn pairs(&self) -> impl Iterator<Item = (&'a str, &'a str)> {
        let mut c = self.cur;
        (0..self.n).filter_map(move |_| Some((c.str().ok()?, c.str().ok()?)))
    }
    pub fn get(&self, key: &str) -> Option<&'a str> {
        self.pairs().find(|(k, _)| *k == key).map(|(_, v)| v)
    }
    pub fn protocol(&self) -> Option<i32> {
        self.get("game.protocol")?.parse().ok()
    }
    /// Mouse sensitivity option (0.0..=1.0), exactly as the client had it.
    pub fn sensitivity(&self) -> Option<f64> {
        self.get("opt.sensitivity")?.parse().ok()
    }
}

impl fmt::Debug for Meta<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self.pairs().filter(|(k, _)| *k != "options.txt" && *k != "script.text")).finish()
    }
}

pub mod packet_flags {
    /// Handled / sent on a thread other than the client main thread (netty). Its position relative
    /// to main-thread events is the real interleaving of that run, but is not tied to tick structure.
    pub const OFF_THREAD: u8 = 1;
    /// (PacketIn) Sub-packet of a bundle; handled inside the bundle on the main thread.
    pub const IN_BUNDLE: u8 = 2;
    /// (PacketIn) The bundle delimiter frame; one opens and one closes every bundle.
    pub const BUNDLE_DELIMITER: u8 = 4;
}

/// A clientbound packet at the moment the client handled it. `frame` is varint packet id + body,
/// after decryption and decompression, exactly as the server sent it.
#[derive(Debug, Clone, Copy)]
pub struct PacketIn<'a> {
    pub conn: u32,
    pub proto: Proto,
    pub flags: u8,
    pub frame: &'a [u8],
}

/// A serverbound packet at the moment the client sent it (`Connection.sendPacket`). `frame` is
/// varint packet id + body, before compression and encryption.
#[derive(Debug, Clone, Copy)]
pub struct PacketOut<'a> {
    pub conn: u32,
    pub proto: Proto,
    pub flags: u8,
    /// Send order across all threads, starting at 0.
    pub seq: u64,
    pub frame: &'a [u8],
}

fn split_id(frame: &[u8]) -> Option<(i32, &[u8])> {
    let mut v = 0u32;
    for (i, b) in frame.iter().enumerate().take(5) {
        v |= ((b & 0x7f) as u32) << (7 * i);
        if b & 0x80 == 0 {
            return Some((v as i32, &frame[i + 1..]));
        }
    }
    None
}

impl<'a> PacketIn<'a> {
    pub fn id(&self) -> Option<i32> {
        split_id(self.frame).map(|x| x.0)
    }
    pub fn body(&self) -> &'a [u8] {
        split_id(self.frame).map(|x| x.1).unwrap_or(&[])
    }
    pub fn off_thread(&self) -> bool {
        self.flags & packet_flags::OFF_THREAD != 0
    }
}

impl<'a> PacketOut<'a> {
    pub fn id(&self) -> Option<i32> {
        split_id(self.frame).map(|x| x.0)
    }
    pub fn body(&self) -> &'a [u8] {
        split_id(self.frame).map(|x| x.1).unwrap_or(&[])
    }
    pub fn off_thread(&self) -> bool {
        self.flags & packet_flags::OFF_THREAD != 0
    }
}

/// Key / button action. Repeat is 2 up to 26.2 (GLFW) and 255 (-1) on 26.3 (SDL).
pub const RELEASE: u8 = 0;
pub const PRESS: u8 = 1;
pub const REPEAT: u8 = 2;
pub const REPEAT_SDL: u8 = 255;

/// An input the client consumed, at the GLFW-callback level plus the semantic chat/command level.
#[derive(Debug, Clone, Copy)]
pub enum Input<'a> {
    /// `KeyboardHandler.keyPress`. `mappings` are the KeyMapping names bound to this key
    /// (`key.forward`, `key.jump`, ...). Up to 26.2 `key` is a GLFW key and `aux` its scancode; on
    /// 26.3 `key` is an SDL scancode, `aux` the SDL keycode and `mods` SDL modifier bits.
    Key { action: u8, key: i32, aux: i32, mods: u32, screen_open: bool, mappings: Strs<'a> },
    /// `KeyboardHandler.charTyped`.
    Char { codepoint: u32 },
    /// `MouseHandler.onButton`. `x`/`y`: cursor position in window coordinates at that moment.
    /// `nanos`: `Util.getNanos()` when the event was handled (the clock `onButton` takes
    /// `Util.getMillis()` from for the double-click rule); absent on tapes made before it existed.
    MouseButton { action: u8, button: u32, mods: u32, x: f64, y: f64, screen_open: bool, mappings: Strs<'a>, nanos: Option<i64> },
    /// `MouseHandler.onMove`: absolute cursor position (virtual and unbounded while grabbed).
    MouseMove { x: f64, y: f64, grabbed: bool, ignored_first: bool, window_active: bool },
    /// `MouseHandler.onScroll`, raw offsets.
    Scroll { dx: f64, dy: f64 },
    /// `MouseHandler.turnPlayer`: the accumulated mouse delta the player is turned by this frame.
    /// Only recorded when non-zero (or when smooth camera is on). `dt` is the frame time vanilla
    /// passes in (seconds); it only matters with smooth camera.
    Turn { dx: f64, dy: f64, dt: f64, smooth_camera: bool, scoping: bool },
    /// Window focus callback.
    Focus { focused: bool },
    /// `ClientPacketListener.sendChat`.
    Chat(&'a str),
    /// `ClientPacketListener.sendCommand` (no leading slash).
    Command(&'a str),
    /// `ClientPacketListener.sendUnattendedCommand`.
    UnattendedCommand(&'a str),
    /// `MouseHandler.onMove` on 26.3 (SDL): absolute position plus the relative motion, which is what
    /// accumulates into the turn while the mouse is grabbed.
    MouseMoveRel { x: f64, y: f64, xrel: f64, yrel: f64, grabbed: bool, ignored_first: bool, window_active: bool },
    Unknown { kind: u8, body: &'a [u8] },
}

/// GUI-level happenings, for localising divergences. The resulting packets are in the tape anyway.
#[derive(Debug, Clone, Copy)]
pub enum Gui<'a> {
    /// `setScreen`: `class` is the screen's Java class name, empty when the screen was closed.
    /// `container` is the menu's container id for container screens, else -1.
    Screen { class: &'a str, container: i32, title: &'a str },
    /// A named action with integer and string arguments, e.g.
    /// `containerInput [containerId, slot, button, inputOrdinal] ["PICKUP"]`. See TAPE.md for the list.
    Action { name: &'a str, ints: Ints<'a>, strs: Strs<'a> },
    Unknown { kind: u8, body: &'a [u8] },
}

#[derive(Clone, Copy)]
pub struct Ints<'a> {
    n: u64,
    cur: Cur<'a>,
}

impl Iterator for Ints<'_> {
    type Item = i64;
    fn next(&mut self) -> Option<i64> {
        if self.n == 0 {
            return None;
        }
        self.n -= 1;
        self.cur.zigzag().ok()
    }
}

impl fmt::Debug for Ints<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(*self).finish()
    }
}

pub mod state_flags {
    pub const ON_GROUND: u32 = 1 << 0;
    pub const HORIZONTAL_COLLISION: u32 = 1 << 1;
    pub const VERTICAL_COLLISION: u32 = 1 << 2;
    pub const SPRINTING: u32 = 1 << 3;
    pub const SHIFT_KEY_DOWN: u32 = 1 << 4;
    pub const CROUCHING: u32 = 1 << 5;
    pub const SWIMMING: u32 = 1 << 6;
    pub const FALL_FLYING: u32 = 1 << 7;
    pub const USING_ITEM: u32 = 1 << 8;
    pub const IN_WATER: u32 = 1 << 9;
    pub const IN_LAVA: u32 = 1 << 10;
    pub const ON_CLIMBABLE: u32 = 1 << 11;
    pub const ABILITY_FLYING: u32 = 1 << 12;
    pub const PASSENGER: u32 = 1 << 13;
    pub const MINOR_HORIZONTAL_COLLISION: u32 = 1 << 14;
    pub const DEAD: u32 = 1 << 15;
    pub const MOUSE_GRABBED: u32 = 1 << 16;
    pub const SCREEN_OPEN: u32 = 1 << 17;
    pub const WINDOW_ACTIVE: u32 = 1 << 18;
}

/// `Minecraft.hitResult` (what the crosshair points at).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Hit {
    None,
    Miss { at: [f64; 3] },
    Block { pos: [i32; 3], face: u8, inside: bool, at: [f64; 3] },
    Entity { id: i32, at: [f64; 3] },
}

/// Snapshot of the local player taken at the end of a client tick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerState {
    pub pos: [f64; 3],
    pub delta: [f64; 3],
    pub y_rot: f32,
    pub x_rot: f32,
    /// See [`state_flags`].
    pub flags: u32,
    /// `Pose` ordinal.
    pub pose: u8,
    /// `GameType` id (0 survival, 1 creative, 2 adventure, 3 spectator), or -1 if unknown.
    pub game_mode: i8,
    /// `Input` record bits as sent in ServerboundPlayerInput: forward 1, backward 2, left 4, right 8,
    /// jump 16, shift 32, sprint 64.
    pub input: u8,
    pub selected_slot: u32,
    pub health: f32,
    pub food: u32,
    pub saturation: f32,
    pub fall_distance: f64,
    /// Entity id of the vehicle, or -1.
    pub vehicle: i32,
    pub hit: Hit,
    pub container_id: i32,
    pub container_state_id: u32,
    /// FNV-1a over the network encoding (`ItemStack.OPTIONAL_STREAM_CODEC`) of every slot of the
    /// inventory menu, in slot order; stable across runs (see TAPE.md).
    pub inventory_hash: u64,
    /// Same over the open container menu; 0 when only the inventory is open.
    pub container_hash: u64,
    pub carried_hash: i32,
    pub carried_count: u32,
    pub entity_id: i32,
    pub xp_level: u32,
    pub xp_progress: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct State {
    pub tick: u64,
    /// `None` while there is no local player (before login, after disconnect).
    pub player: Option<PlayerState>,
}

#[derive(Debug, Clone, Copy)]
pub enum Event<'a> {
    Meta(Meta<'a>),
    /// Start of `Minecraft.runTick` (one per rendered frame). Packets queued for the main thread are
    /// handled right after this, then 0..=10 ticks run, then the mouse turn, then rendering.
    FrameStart { frame: u64, advance_game_time: bool },
    /// Entry of `Minecraft.tick()`. `tick` counts calls since the client started.
    TickStart { tick: u64 },
    /// Return of `Minecraft.tick()`.
    TickEnd { tick: u64 },
    PacketIn(PacketIn<'a>),
    PacketOut(PacketOut<'a>),
    Input(Input<'a>),
    State(State),
    Gui(Gui<'a>),
    /// Free-form recorder note (script start, anomalies such as `encode-mismatch`, `wire-reorder`).
    Note(&'a str),
    /// The script finished; `reason` is "ok" or "failed: ...". Events after this are client shutdown.
    End(&'a str),
    /// A named client-side moment that no packet or input shows. Names so far:
    /// `loadingPacketsReceived` (`LevelLoadTracker.loadingPacketsReceived`: the join starts waiting for
    /// the player's chunk section) and `playerSectionCompiled` (the Runnable from
    /// `LevelLoadTracker.getPlayerCompiledSectionCallback` ran; 26.2+). `off_thread`: not on the main thread.
    Mark { name: &'a str, off_thread: bool },
    Unknown { tag: u64, body: &'a [u8] },
}

impl Event<'_> {
    pub fn name(&self) -> &'static str {
        match self {
            Event::Meta(_) => "Meta",
            Event::FrameStart { .. } => "FrameStart",
            Event::TickStart { .. } => "TickStart",
            Event::TickEnd { .. } => "TickEnd",
            Event::PacketIn(_) => "PacketIn",
            Event::PacketOut(_) => "PacketOut",
            Event::Input(_) => "Input",
            Event::State(_) => "State",
            Event::Gui(_) => "Gui",
            Event::Note(_) => "Note",
            Event::End(_) => "End",
            Event::Mark { .. } => "Mark",
            Event::Unknown { .. } => "Unknown",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Record<'a> {
    /// Monotonic nanoseconds since the tape was opened.
    pub nanos: u64,
    /// Byte offset of the record in the tape file.
    pub offset: usize,
    pub event: Event<'a>,
}

/// A whole tape held in memory (or mmapped).
#[derive(Clone, Copy)]
pub struct Tape<'a> {
    bytes: &'a [u8],
}

impl<'a> Tape<'a> {
    pub fn new(bytes: &'a [u8]) -> Result<Tape<'a>, TapeError> {
        if bytes.len() < MAGIC.len() || &bytes[..MAGIC.len()] != MAGIC {
            return Err(TapeError::BadMagic);
        }
        Ok(Tape { bytes })
    }

    pub fn records(&self) -> Records<'a> {
        Records { bytes: self.bytes, pos: MAGIC.len(), nanos: 0, done: false }
    }

    /// The header record, if the tape has one (it is written on the first frame).
    pub fn meta(&self) -> Option<Meta<'a>> {
        self.records().take(8).find_map(|r| match r {
            Ok(Record { event: Event::Meta(m), .. }) => Some(m),
            _ => None,
        })
    }
}

/// Iterator over a tape's records. Yields `Err` once (then stops) if the tape is truncated or malformed.
pub struct Records<'a> {
    bytes: &'a [u8],
    pos: usize,
    nanos: u64,
    done: bool,
}

impl<'a> Iterator for Records<'a> {
    type Item = Result<Record<'a>, TapeError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done || self.pos >= self.bytes.len() {
            return None;
        }
        let offset = self.pos;
        let mut c = Cur { b: &self.bytes[offset..] };
        let header = (|| Ok::<_, &'static str>((c.varint()?, c.varint()? as usize)))();
        let (tag, len) = match header {
            Ok(h) => h,
            Err(_) => {
                self.done = true;
                return Some(Err(TapeError::Truncated { offset }));
            }
        };
        if c.b.len() < len {
            self.done = true;
            return Some(Err(TapeError::Truncated { offset }));
        }
        let header_len = self.bytes.len() - offset - c.b.len();
        let mut body = Cur { b: &c.b[..len] };
        self.pos = offset + header_len + len;
        match parse(tag, &mut body) {
            Ok((dt, event)) => {
                self.nanos += dt;
                Some(Ok(Record { nanos: self.nanos, offset, event }))
            }
            Err(what) => {
                self.done = true;
                Some(Err(TapeError::Malformed { offset, tag, what }))
            }
        }
    }
}

fn parse<'a>(t: u64, c: &mut Cur<'a>) -> R<(u64, Event<'a>)> {
    let dt = c.varint()?;
    let event = match t {
        tag::META => {
            let n = c.varint()?;
            Event::Meta(Meta { n, cur: *c })
        }
        tag::FRAME_START => Event::FrameStart { frame: c.varint()?, advance_game_time: c.bool()? },
        tag::TICK_START => Event::TickStart { tick: c.varint()? },
        tag::TICK_END => Event::TickEnd { tick: c.varint()? },
        tag::PACKET_IN => Event::PacketIn(PacketIn { conn: c.varint()? as u32, proto: Proto::from(c.u8()?), flags: c.u8()?, frame: c.b }),
        tag::PACKET_OUT => Event::PacketOut(PacketOut {
            conn: c.varint()? as u32,
            proto: Proto::from(c.u8()?),
            flags: c.u8()?,
            seq: c.varint()?,
            frame: c.b,
        }),
        tag::INPUT => Event::Input(parse_input(c)?),
        tag::STATE => Event::State(parse_state(c)?),
        tag::GUI => Event::Gui(match c.u8()? {
            0 => Gui::Screen { class: c.str()?, container: c.zigzag()? as i32, title: c.str()? },
            1 => {
                let name = c.str()?;
                let n = c.varint()?;
                let ints = Ints { n, cur: *c };
                for _ in 0..n {
                    c.zigzag()?;
                }
                Gui::Action { name, ints, strs: Strs::read(c)? }
            }
            kind => Gui::Unknown { kind, body: c.b },
        }),
        tag::NOTE => Event::Note(c.str()?),
        tag::END => Event::End(c.str()?),
        tag::MARK => Event::Mark { name: c.str()?, off_thread: c.u8()? & 1 != 0 },
        _ => Event::Unknown { tag: t, body: c.b },
    };
    Ok((dt, event))
}

fn parse_input<'a>(c: &mut Cur<'a>) -> R<Input<'a>> {
    Ok(match c.u8()? {
        0 => Input::Key {
            action: c.u8()?,
            key: c.zigzag()? as i32,
            aux: c.zigzag()? as i32,
            mods: c.varint()? as u32,
            screen_open: c.bool()?,
            mappings: Strs::read(c)?,
        },
        1 => Input::Char { codepoint: c.varint()? as u32 },
        2 => Input::MouseButton {
            action: c.u8()?,
            button: c.varint()? as u32,
            mods: c.varint()? as u32,
            x: c.f64()?,
            y: c.f64()?,
            screen_open: c.bool()?,
            mappings: Strs::read(c)?,
            nanos: if c.b.len() >= 8 { Some(c.u64()? as i64) } else { None },
        },
        3 => {
            let (x, y, f) = (c.f64()?, c.f64()?, c.u8()?);
            Input::MouseMove { x, y, grabbed: f & 1 != 0, ignored_first: f & 2 != 0, window_active: f & 4 != 0 }
        }
        4 => Input::Scroll { dx: c.f64()?, dy: c.f64()? },
        5 => {
            let (dx, dy, dt, f) = (c.f64()?, c.f64()?, c.f64()?, c.u8()?);
            Input::Turn { dx, dy, dt, smooth_camera: f & 1 != 0, scoping: f & 2 != 0 }
        }
        6 => Input::Focus { focused: c.bool()? },
        7 => Input::Chat(c.str()?),
        8 => Input::Command(c.str()?),
        9 => Input::UnattendedCommand(c.str()?),
        10 => {
            let (x, y, xrel, yrel, f) = (c.f64()?, c.f64()?, c.f64()?, c.f64()?, c.u8()?);
            Input::MouseMoveRel { x, y, xrel, yrel, grabbed: f & 1 != 0, ignored_first: f & 2 != 0, window_active: f & 4 != 0 }
        }
        kind => Input::Unknown { kind, body: c.b },
    })
}

fn parse_state(c: &mut Cur<'_>) -> R<State> {
    let tick = c.varint()?;
    if c.u8()? == 0 {
        return Ok(State { tick, player: None });
    }
    let pos = c.vec3()?;
    let delta = c.vec3()?;
    let y_rot = c.f32()?;
    let x_rot = c.f32()?;
    let flags = c.varint()? as u32;
    let pose = c.u8()?;
    let game_mode = c.u8()? as i8 - 1;
    let input = c.u8()?;
    let selected_slot = c.varint()? as u32;
    let health = c.f32()?;
    let food = c.varint()? as u32;
    let saturation = c.f32()?;
    let fall_distance = c.f64()?;
    let vehicle = c.zigzag()? as i32;
    let hit = match c.u8()? {
        0 => Hit::None,
        1 => Hit::Miss { at: c.vec3()? },
        2 => Hit::Block {
            pos: [c.zigzag()? as i32, c.zigzag()? as i32, c.zigzag()? as i32],
            face: c.u8()?,
            inside: c.bool()?,
            at: c.vec3()?,
        },
        3 => Hit::Entity { id: c.varint()? as i32, at: c.vec3()? },
        _ => return Err("unknown hit result type"),
    };
    let player = PlayerState {
        pos,
        delta,
        y_rot,
        x_rot,
        flags,
        pose,
        game_mode,
        input,
        selected_slot,
        health,
        food,
        saturation,
        fall_distance,
        vehicle,
        hit,
        container_id: c.zigzag()? as i32,
        container_state_id: c.varint()? as u32,
        inventory_hash: c.u64()?,
        container_hash: c.u64()?,
        carried_hash: c.u32()? as i32,
        carried_count: c.varint()? as u32,
        entity_id: c.zigzag()? as i32,
        xp_level: c.varint()? as u32,
        xp_progress: c.f32()?,
    };
    Ok(State { tick, player: Some(player) })
}

/// Writes a human-readable summary: event histogram, anomalies, and the serverbound packet ids
/// sent in each tick (`tick: proto:id ...`, `*` marks off-thread sends, `-` sends between ticks).
pub fn summarize(bytes: &[u8], out: &mut dyn std::io::Write, max_ticks: usize) -> Result<Summary, Box<dyn std::error::Error>> {
    let tape = Tape::new(bytes)?;
    let mut s = Summary::default();
    let mut hist: std::collections::BTreeMap<&'static str, u64> = Default::default();
    let mut tick: Option<u64> = None;
    let mut line = String::new();
    let mut lines = 0usize;
    let mut flush = |label: String, line: &mut String, out: &mut dyn std::io::Write| -> std::io::Result<()> {
        if !line.is_empty() && lines < max_ticks {
            writeln!(out, "  {label:>8}:{line}")?;
            lines += 1;
        }
        line.clear();
        Ok(())
    };
    if let Some(m) = tape.meta() {
        writeln!(out, "version {} protocol {} player {}", m.get("game.version").unwrap_or("?"), m.get("game.protocol").unwrap_or("?"), m.get("player.name").unwrap_or("?"))?;
    }
    for rec in tape.records() {
        let rec = match rec {
            Ok(r) => r,
            Err(TapeError::Truncated { offset }) => {
                s.truncated = true;
                writeln!(out, "  (tape truncated at byte {offset})")?;
                break;
            }
            Err(e) => return Err(e.into()),
        };
        s.records += 1;
        s.nanos = rec.nanos;
        *hist.entry(rec.event.name()).or_default() += 1;
        match rec.event {
            Event::TickStart { tick: t } => {
                flush("-".into(), &mut line, out)?;
                tick = Some(t);
                s.ticks += 1;
            }
            Event::TickEnd { tick: t } => {
                flush(t.to_string(), &mut line, out)?;
                tick = None;
            }
            Event::PacketOut(p) => {
                s.packets_out += 1;
                use std::fmt::Write;
                let _ = write!(line, " {}:{:#04x}{}", p.proto as u8, p.id().unwrap_or(-1), if p.off_thread() { "*" } else { "" });
            }
            Event::PacketIn(_) => s.packets_in += 1,
            Event::Note(n) => {
                s.notes += 1;
                if n.starts_with("encode-mismatch") || n.starts_with("hook-error") || n.starts_with("packet-in without") {
                    s.anomalies += 1;
                }
            }
            Event::End(reason) => s.ended_ok = reason == "ok",
            _ => {}
        }
    }
    flush("-".into(), &mut line, out)?;
    writeln!(out, "histogram: {hist:?}")?;
    writeln!(out, "{s:?}")?;
    Ok(s)
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Summary {
    pub records: u64,
    pub ticks: u64,
    pub packets_in: u64,
    pub packets_out: u64,
    pub notes: u64,
    /// Recorder self-check failures (encode mismatches, hook errors). Must be 0 for a usable tape.
    pub anomalies: u64,
    pub truncated: bool,
    pub ended_ok: bool,
    pub nanos: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn varint(out: &mut Vec<u8>, mut v: u64) {
        while v >= 0x80 {
            out.push((v as u8 & 0x7f) | 0x80);
            v >>= 7;
        }
        out.push(v as u8);
    }

    fn record(out: &mut Vec<u8>, tag: u64, dt: u64, body: &[u8]) {
        let mut b = Vec::new();
        varint(&mut b, dt);
        b.extend_from_slice(body);
        varint(out, tag);
        varint(out, b.len() as u64);
        out.extend_from_slice(&b);
    }

    #[test]
    fn synthetic() {
        let mut t = MAGIC.to_vec();
        record(&mut t, tag::TICK_START, 5, &[7]);
        // PacketOut conn 0, play, off-thread, seq 300, frame = id 0x1b + [1,2]
        record(&mut t, tag::PACKET_OUT, 1000, &[0, 4, 1, 0xac, 0x02, 0x1b, 1, 2]);
        // Input::Key press of W (87) with one mapping
        let mut k = vec![0, 1, 174, 1, 0, 0, 0, 1, 11];
        k.extend_from_slice(b"key.forward");
        record(&mut t, tag::INPUT, 1, &k);
        record(&mut t, tag::TICK_END, 2, &[7]);
        record(&mut t, 99, 0, &[1, 2, 3]);
        let full = t.len();
        record(&mut t, tag::NOTE, 0, &[3, b'a', b'b', b'c']);
        let recs: Vec<_> = Tape::new(&t).unwrap().records().collect::<Result<_, _>>().unwrap();
        assert_eq!(recs.len(), 6);
        assert_eq!(recs[1].nanos, 1005);
        match recs[1].event {
            Event::PacketOut(p) => {
                assert_eq!((p.proto, p.seq, p.id(), p.body(), p.off_thread()), (Proto::Play, 300, Some(0x1b), &[1u8, 2][..], true));
            }
            ref e => panic!("{e:?}"),
        }
        match recs[2].event {
            Event::Input(Input::Key { action: PRESS, key: 87, mappings, .. }) => assert!(mappings.contains("key.forward")),
            ref e => panic!("{e:?}"),
        }
        assert!(matches!(recs[4].event, Event::Unknown { tag: 99, .. }));
        assert!(matches!(recs[5].event, Event::Note("abc")));
        // a tape cut mid-record yields the complete records, then Truncated
        let cut: Vec<_> = Tape::new(&t[..full + 3]).unwrap().records().collect();
        assert_eq!(cut.len(), 6);
        assert_eq!(cut[5].clone().unwrap_err(), TapeError::Truncated { offset: full });
        assert_eq!(Tape::new(b"nope").err(), Some(TapeError::BadMagic));
    }

    /// Parses real tapes: $GOLEM_TAPE (a file or a directory), else every `*.tape` under `lab/tapes`.
    /// Prints the event histogram and the serverbound packet ids per tick of each
    /// (`cargo test -p golem tape:: -- --nocapture`).
    #[test]
    fn real_tapes() {
        let root = std::env::var("GOLEM_TAPE")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|_| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../lab/tapes"));
        let mut files = Vec::new();
        let mut stack = vec![root];
        while let Some(p) = stack.pop() {
            if p.is_dir() {
                stack.extend(std::fs::read_dir(&p).unwrap().map(|e| e.unwrap().path()));
            } else if p.extension().is_some_and(|e| e == "tape") {
                files.push(p);
            }
        }
        files.sort();
        if files.is_empty() {
            eprintln!("no tapes found; record some with lab/record (see lab/README.md)");
            return;
        }
        let max_ticks = std::env::var("GOLEM_TAPE_TICKS").ok().and_then(|v| v.parse().ok()).unwrap_or(12);
        for f in &files {
            let bytes = std::fs::read(f).unwrap();
            println!("== {} ({} bytes)", f.display(), bytes.len());
            let mut out = Vec::new();
            let s = summarize(&bytes, &mut out, max_ticks).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
            print!("{}", String::from_utf8_lossy(&out));
            assert!(s.records > 0 && s.packets_out > 0, "{}: empty tape", f.display());
            assert_eq!(s.anomalies, 0, "{}: recorder anomalies", f.display());
            // every State must follow the TickEnd of the same tick, and seq numbers must be dense
            let mut last_end = None;
            let mut seq = 0;
            for rec in Tape::new(&bytes).unwrap().records().flatten() {
                match rec.event {
                    Event::TickEnd { tick } => last_end = Some(tick),
                    Event::State(st) => assert_eq!(Some(st.tick), last_end),
                    Event::PacketOut(p) => {
                        assert_eq!(p.seq, seq);
                        seq += 1;
                    }
                    _ => {}
                }
            }
        }
    }
}
