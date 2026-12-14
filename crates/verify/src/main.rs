//! golem-verify: replays a tape recorded from the real vanilla client into golem and checks that
//! golem sends exactly what vanilla sent.
//!
//! The tape gives, in main-thread order: every clientbound packet as vanilla handled it, every
//! input, every tick boundary, every serverbound packet vanilla sent, and a player snapshot per
//! tick. We feed golem the same packets, inputs and ticks in the same order and require:
//!   1. the same serverbound frames, byte for byte, in the same order and at the same place
//!      relative to the packets/ticks around them;
//!   2. the same player state after every tick (bit-exact position, velocity, rotation, flags),
//!      which localises a divergence to the tick where it starts rather than where it first
//!      shows up in a packet.
//!
//! Fields that vanilla itself does not reproduce between two runs (they depend on wall-clock
//! time) are masked, and every use of a mask is counted and reported.
//!
//!   golem-verify [--all] [--quiet] <tape>...

mod io;

use golem::tape::{self, Event, Proto, Tape};
use golem_client::{Client, Config};
use golem_proto::sb::SbPlayPacket as SP;
use golem_proto::types::{ChatVisibility, ClientInformation, HumanoidArm, ParticleStatus};
use golem_proto::{decode_serverbound, Serverbound, State, Version};
use std::collections::BTreeMap;

fn proto_state(p: Proto) -> State {
    match p {
        Proto::Handshake => State::Handshake,
        Proto::Status => State::Status,
        Proto::Login => State::Login,
        Proto::Configuration => State::Configuration,
        Proto::Play | Proto::Unknown => State::Play,
    }
}

fn describe(state: State, v: Version, frame: &[u8]) -> String {
    match decode_serverbound(state, v, frame) {
        Ok(p) => {
            let mut s = format!("{p:?}");
            if s.len() > 400 {
                s.truncate(400);
                s.push('…');
            }
            s
        }
        Err(e) => format!("<undecodable: {e}> {}", hex(frame)),
    }
}

fn hex(b: &[u8]) -> String {
    let mut s: String = b.iter().take(64).map(|x| format!("{x:02x}")).collect();
    if b.len() > 64 {
        s.push('…');
    }
    s
}

/// Are these two different frames "the same packet" once fields that depend on wall-clock time
/// are ignored? Returns the mask name.
fn masked_equal(state: State, v: Version, want: &[u8], got: &[u8]) -> Option<&'static str> {
    let (Ok(a), Ok(b)) = (decode_serverbound(state, v, want), decode_serverbound(state, v, got)) else { return None };
    match (a, b) {
        // desiredChunksPerTick is computed from System.nanoTime() between two packets.
        (Serverbound::Play(SP::ChunkBatchReceived(_)), Serverbound::Play(SP::ChunkBatchReceived(_))) => Some("chunk_batch_received.desired_chunks_per_tick (wall clock)"),
        // sendChat / sendCommand stamp the packet with Instant.now() and a SecureRandom salt
        // (Crypt.SaltSupplier); neither is a function of anything on the tape. Every other field
        // (text, signature presence, argument signature names, last-seen update) must be equal.
        (Serverbound::Play(SP::Chat(mut a)), Serverbound::Play(SP::Chat(mut b))) => {
            (a.timestamp, a.salt, b.timestamp, b.salt) = (0, 0, 0, 0);
            // A signature covers timestamp and salt, so it differs exactly when it exists.
            let signed = a.signature.is_some() && b.signature.is_some();
            if signed {
                (a.signature, b.signature) = (None, None);
            }
            (a == b).then_some(if signed { "chat.timestamp/salt/signature (wall clock, random salt)" } else { "chat.timestamp/salt (wall clock, random salt)" })
        }
        (Serverbound::Play(SP::ChatCommandSigned(mut a)), Serverbound::Play(SP::ChatCommandSigned(mut b))) => {
            (a.timestamp, a.salt, b.timestamp, b.salt) = (0, 0, 0, 0);
            let names = |p: &golem_proto::sb::ChatCommandSigned| p.argument_signatures.iter().map(|s| s.name.clone()).collect::<Vec<_>>();
            let same_names = names(&a) == names(&b);
            let signed = !a.argument_signatures.is_empty();
            a.argument_signatures.clear();
            b.argument_signatures.clear();
            (a == b && same_names).then_some(if signed { "chat_command_signed.timestamp/salt/signatures (wall clock, random salt)" } else { "chat_command_signed.timestamp/salt (wall clock, random salt)" })
        }
        _ => None,
    }
}

/// `ServerboundContainerClickPacket` fields whose order vanilla does not define: the entries of a
/// hashed stack's component patch (`HashedPatchMap` is built from an `IdentityHashMap`, so its
/// iteration order depends on object identity hashes). Two clicks equal up to that order are the
/// same packet. Returns the decoded clicks for the quick-craft check.
fn hashed_sets_equal(v: Version, want: &[u8], got: &[u8]) -> Option<(golem_proto::sb::ContainerClick, golem_proto::sb::ContainerClick)> {
    let (Ok(Serverbound::Play(SP::ContainerClick(a))), Ok(Serverbound::Play(SP::ContainerClick(b)))) = (decode_serverbound(State::Play, v, want), decode_serverbound(State::Play, v, got)) else { return None };
    fn norm(mut p: golem_proto::sb::ContainerClick) -> golem_proto::sb::ContainerClick {
        let sort = |h: &mut Option<golem_proto::item::HashedItem>| {
            if let Some(h) = h {
                h.components.added.sort();
                h.components.removed.sort();
            }
        };
        for s in &mut p.changed_slots {
            sort(&mut s.stack);
        }
        sort(&mut p.carried_item);
        p
    }
    Some((norm(a), norm(b)))
}

/// `quickCraftToSlots` sends one QUICK_CRAFT click per dragged slot while iterating a
/// `HashSet<Slot>` (identity hashes): the slot order of those middle clicks is arbitrary in
/// vanilla. Such a run is compared as a multiset of slots.
fn is_quick_craft_add(p: &golem_proto::sb::ContainerClick) -> bool {
    p.input == golem_proto::sb::ContainerInput::QuickCraft && p.button_num & 3 == 1
}

/// Tape `Gui::Action` names that record calls the inventory module makes from raw input (they
/// are compared with golem's own calls, never replayed).
const INVENTORY_ACTIONS: [&str; 12] = ["containerInput", "inventoryButtonClick", "placeRecipe", "creativeItemAdd", "creativeItemDrop", "slotStateChanged", "anvilName", "merchantSelect", "signDone", "bookSave", "bookSign", "respawn"];

#[derive(Default)]
struct Outcome {
    ticks: u64,
    packets_in: u64,
    out_expected: u64,
    out_matched: u64,
    masked: BTreeMap<&'static str, u64>,
    state_checked: u64,
    first_state_divergence: Option<String>,
    first_packet_divergence: Option<String>,
    /// GUI-level calls and screen changes that differ from the tape's `Gui` records.
    first_gui_divergence: Option<String>,
    /// Packets equal only up to an order vanilla leaves undefined (see `hashed_sets_equal`).
    set_compared: BTreeMap<&'static str, u64>,
    unsupported_inputs: BTreeMap<String, u64>,
    /// Cursor records replayed after the previous frame's render (`polled_cursor_moves`).
    polled_cursor_moves: u64,
    decode_errors: u64,
    /// Driver requests answered from the tape (crate::io).
    answered: BTreeMap<&'static str, u64>,
}

impl Outcome {
    fn passed(&self) -> bool {
        self.first_packet_divergence.is_none() && self.first_state_divergence.is_none() && self.first_gui_divergence.is_none() && self.decode_errors == 0
    }
}

/// The origin of `Util.getMillis()` on the tape's time axis, recovered from the tick timer: every
/// frame `DeltaTracker.Timer.advanceGameTime(Util.getMillis())` runs
/// `floor((ms - c) / 50) - floor((msBefore - c) / 50)` ticks, so the tick counts of the frames
/// around a moment fix `c` modulo 50 ms there. Returns `(tape time, -c)` samples every 2 s, each
/// fitted to the frames within 10 s (the phase drifts by a fraction of a millisecond over tens of
/// seconds on real tapes; why is not understood). Used for the double-click rule (250 ms between
/// `Util.getMillis()` values); the Meta record's `time.nanoTime` is read some time before the
/// record is written, which is too coarse for that.
fn calibrate_millis(t: &Tape) -> Vec<(i64, i64)> {
    let mut frames: Vec<(i64, u32, bool)> = Vec::new();
    for r in t.records().flatten() {
        match r.event {
            Event::FrameStart { advance_game_time, .. } => frames.push((r.nanos as i64, 0, advance_game_time)),
            Event::TickStart { .. } => {
                if let Some(f) = frames.last_mut() {
                    f.1 += 1;
                }
            }
            _ => {}
        }
    }
    let adv: Vec<(i64, u32)> = frames.iter().filter(|f| f.2).map(|f| (f.0, f.1)).collect();
    let mut out = Vec::new();
    if adv.len() < 50 {
        return out;
    }
    let ms = 1_000_000i64;
    let period = 50 * ms;
    let (first, last) = (adv[0].0, adv[adv.len() - 1].0);
    let mut at = first;
    while at <= last {
        let lo_t = at - 10_000 * ms;
        let hi_t = at + 10_000 * ms;
        let win: Vec<(i64, u32)> = adv.iter().copied().filter(|f| f.0 >= lo_t && f.0 <= hi_t).collect();
        if win.len() >= 50 {
            let mut best_run: (u64, i64, i64) = (u64::MAX, 0, 0);
            let (mut prev_bad, mut run_start) = (u64::MAX, 0i64);
            let mut c = 0i64;
            while c < period {
                let mut bad = 0u64;
                for w in win.windows(2) {
                    let (t0, t1, n1) = (w[0].0, w[1].0, w[1].1);
                    if n1 < 10 && (t1 - c).div_euclid(period) - (t0 - c).div_euclid(period) != n1 as i64 {
                        bad += 1;
                    }
                }
                if bad != prev_bad {
                    run_start = c;
                }
                if bad < best_run.0 || (bad == best_run.0 && c - run_start > best_run.2 - best_run.1) {
                    best_run = (bad, run_start, c);
                }
                prev_bad = bad;
                c += 10_000;
            }
            let c = (best_run.1 + best_run.2) / 2;
            if std::env::var_os("GOLEM_VERIFY_CLOCK").is_some() {
                eprintln!("  clock at {:.1}s: origin {:.3} ms mod 50 ({} of {} frames off)", at as f64 / 1e9, c as f64 / 1e6, best_run.0, win.len());
            }
            out.push((at, -c));
        }
        at += 2_000 * ms;
    }
    out
}

/// Which `MouseMoveRel` records SDL delivered from `RenderSystem.pollEvents` (indices into the
/// record stream). The verifier replays those after the previous frame's render pass.
///
/// Why the order matters. 26.3 `Minecraft.run` loops `RenderSystem.pollEvents(sdlEventHandler);
/// runTick(...)`, and the `FrameStart` record is written at `runTick`'s entry. `runTick` ends with
/// `mouseHandler.handleAccumulatedMovement()` and `renderFrame` (the render pass sets a container
/// screen's `hoveredSlot` from `MouseHandler.xpos/ypos`). `SDLEventHandler.handleMouseMotionEvent`
/// runs `minecraft.execute(() -> mouseHandler.onMove(...))`, which on the game thread outside a
/// task runs at once (`BlockableEventLoop.execute`: `scheduleExecutables()` is false). So a motion
/// event SDL queued is recorded just before `FrameStart` N but reached `onMove` after frame N-1's
/// render. The verifier sends frame N-1's `Frame` (handleAccumulatedMovement + render) at
/// `FrameStart` N, which would put the move first.
///
/// Telling them from scripted input. The lab's `Driver` (recorder/src/golem/rec/Driver.java)
/// injects every cursor move from its `beforeTick`/`afterTick` hooks, i.e. inside `runTick` before
/// the render, so those must stay before the `Frame`. Each goes through `Driver.moveTo(x, y)`,
/// which calls `onMove(window, x, y, x - mh.xpos(), y - mh.ypos())`: for a driver move,
/// `xrel == x - xpos` and `yrel == y - ypos` hold bit for bit (both sides are the same double
/// subtraction). SDL computes its relative motion from its own idea of the cursor, which knows
/// nothing of the driver's injected positions (it only sees warps), so an SDL event fails that
/// test whenever it moves `MouseHandler`'s cursor. A record is taken as delivered by
/// `pollEvents` only if it fails the test *and* nothing but inputs and off-thread records lies
/// between it and the next `FrameStart` (where `pollEvents` runs). A record that fails the test
/// anywhere else keeps its recorded order.
///
/// `xpos`/`ypos` are followed from the tape alone (never from golem's state, so golem cannot
/// influence the decision): `onMove` always ends with `xpos = x`; a `MouseButton` record carries
/// the position `onButton` saw; `grabMouse`/`releaseMouse` put it at the window centre (seen as
/// the `grabbed` flag changing); `Gui.setScreen` (the `Gui::Screen` record) also ends with
/// `resyncMousePosition`, which reads the OS cursor. In recordings the OS cursor is where SDL last
/// warped it, the window centre, because the driver never moves the OS cursor.
///
/// Still ambiguous: an SDL event with `x - xrel == xpos` (SDL's cursor agreeing with
/// `MouseHandler`'s). In recordings that is a warp to the centre while `xpos` is already the
/// centre: `xrel = yrel = 0` and the position does not change, so the render reads the same cursor
/// whichever order it is replayed in. A real mouse moving during a recording could produce one
/// that moves the cursor; telling that apart needs a record at the end of `runTick` (after
/// `renderFrame`), or the recorder marking driver-injected input. GLFW tapes (26.1.2, 26.2:
/// `MouseMove`, no relative motion) carry no such information, and none of them has a cursor
/// record at frame start; the rule is not applied to them.
fn polled_cursor_moves(t: &Tape, meta: &tape::Meta) -> std::collections::HashSet<usize> {
    let num = |k: &str, d: f64| meta.get(k).and_then(|s| s.parse::<f64>().ok()).unwrap_or(d);
    // grabMouse/releaseMouse: getScreenWidth() / 2.0 (integer division first)
    let centre = (((num("window.screenWidth", 640.0) as i64) / 2) as f64, ((num("window.screenHeight", 480.0) as i64) / 2) as f64);
    let recs: Vec<_> = t.records().map_while(Result::ok).collect();
    let mut out = std::collections::HashSet::new();
    let (mut pos, mut grabbed): (Option<(f64, f64)>, Option<bool>) = (None, None);
    for (i, r) in recs.iter().enumerate() {
        match r.event {
            Event::Gui(tape::Gui::Screen { .. }) => pos = Some(centre),
            Event::Input(tape::Input::MouseButton { x, y, .. }) => pos = Some((x, y)),
            Event::Input(tape::Input::MouseMoveRel { x, y, xrel, yrel, grabbed: g, .. }) => {
                if grabbed.is_some_and(|was| was != g) {
                    pos = Some(centre);
                }
                grabbed = Some(g);
                let scripted = pos.is_none_or(|(px, py)| xrel == x - px && yrel == y - py);
                if !scripted {
                    let at_frame_start = recs[i + 1..]
                        .iter()
                        .find(|r| match r.event {
                            Event::Input(_) => false,
                            Event::PacketIn(p) => !p.off_thread(),
                            Event::PacketOut(p) => !p.off_thread(),
                            Event::Mark { off_thread, .. } => !off_thread,
                            _ => true,
                        })
                        .is_some_and(|r| matches!(r.event, Event::FrameStart { .. }));
                    if at_frame_start {
                        out.insert(i);
                    }
                }
                pos = Some((x, y));
            }
            _ => {}
        }
    }
    out
}

fn parse_client_information(meta: &tape::Meta) -> ClientInformation {
    // The recorder stores what the client sends as text; until that text is parsed field by
    // field, take the fields from the options it was built from.
    let get = |k: &str| meta.get(k);
    ClientInformation {
        language: "en_us".into(),
        view_distance: get("opt.renderDistance").and_then(|s| s.parse().ok()).unwrap_or(12),
        chat_visibility: ChatVisibility::Full,
        chat_colors: true,
        model_customisation: 0x7f,
        main_hand: HumanoidArm::Right,
        text_filtering_enabled: false,
        allows_listing: true,
        particle_status: ParticleStatus::All,
    }
}

fn verify(path: &str, keep_going: bool, quiet: bool) -> Result<Outcome, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    let t = Tape::new(&bytes).map_err(|e| format!("{path}: {e:?}"))?;
    let meta = t.meta().ok_or("tape has no Meta record")?;
    let v = Version::from_protocol(meta.protocol().ok_or("no game.protocol")?).ok_or("unsupported protocol")?;
    let name = meta.get("player.name").unwrap_or("golem").to_owned();
    let uuid = meta.get("player.uuid").and_then(golem::wire::parse_uuid).unwrap_or(0);

    let mut out = Outcome::default();
    let mut client: Option<Client> = None;
    // The handshake carries host/port, which only the tape knows: build the client from it.
    let mut cur_tick = 0u64;
    let mut records = t.records().peekable();
    let polled = polled_cursor_moves(&t, &meta);
    // Look-ahead index: ticks in which vanilla sent player_loaded (see Client::player_section_compiled).
    let mut loaded_ticks = Vec::new();
    // `Util.getNanos()` at the tape's time origin (Meta `time.nanoTime` was read when the Meta
    // record was written): the inventory's double-click clock.
    let mut clock_offset_nanos = 0i64;
    // Tapes record Util.getNanos() with every mouse button (TAPE.md); older tapes get the origin
    // fitted from the tick timer instead.
    let recorded_clock = t.records().flatten().any(|r| matches!(r.event, Event::Input(tape::Input::MouseButton { nanos: Some(_), .. })));
    let calibrated = if recorded_clock { Vec::new() } else { calibrate_millis(&t) };
    let mut calib_i = 0usize;
    {
        let mut tick = 0;
        for r in t.records().flatten() {
            if let (Event::Meta(_), Some(n)) = (&r.event, meta.get("time.nanoTime").and_then(|s| s.parse::<i64>().ok())) {
                clock_offset_nanos = n - r.nanos as i64;
            }
            match r.event {
                Event::TickStart { tick: n } => tick = n,
                Event::PacketOut(p) if p.proto == Proto::Play => {
                    if let Ok(Serverbound::Play(SP::PlayerLoaded(_))) = decode_serverbound(State::Play, v, p.frame) {
                        loaded_ticks.push(tick);
                    }
                }
                _ => {}
            }
        }
    }

    // Vanilla sends from two threads: the main thread (ticks, main-thread packet handlers) and the
    // netty thread (replies to packets handled there, and the connect sequence). The order *within*
    // each thread is deterministic; how the two interleave is a race in vanilla itself. So golem's
    // output is compared as two independent ordered streams.
    let mut pend_main: std::collections::VecDeque<Vec<u8>> = Default::default();
    let mut pend_off: std::collections::VecDeque<Vec<u8>> = Default::default();
    let mut io = io::StandIn::new(&t, v);
    let mut rec_idx = 0usize;
    let mut qc_run: Vec<(i16, i16)> = Vec::new();
    let mut qc_calls: Vec<(i64, i64)> = Vec::new();
    // inside Minecraft.tick() / this frame's render already replayed (see FrameStart)
    let (mut in_tick, mut frame_rendered) = (false, false);
    macro_rules! collect {
        ($c:expr, $q:expr) => {
            io.take_events(&mut *$c);
            while let Some(f) = $c.pop_out() {
                $q.push_back(f);
            }
        };
    }

    macro_rules! diverge {
        ($slot:expr, $($a:tt)*) => {{
            let msg = format!($($a)*);
            if !quiet { eprintln!("  ✗ {msg}"); }
            if $slot.is_none() { $slot = Some(msg); }
        }};
    }

    while let Some(rec) = records.next() {
        let index = rec_idx;
        rec_idx += 1;
        let rec = match rec {
            Ok(r) => r,
            Err(_) => break, // truncated tail = end of tape
        };
        let at = format!("tick {cur_tick} (+{:.3}s)", rec.nanos as f64 / 1e9);
        if let Some(c) = &mut client {
            c.set_time_nanos(rec.nanos as i64);
            // the locally fitted Util.getMillis origin (calibrate_millis)
            while calib_i + 1 < calibrated.len() && calibrated[calib_i + 1].0 <= rec.nanos as i64 {
                calib_i += 1;
            }
            if let Some(&(_, off)) = calibrated.get(calib_i) {
                c.inventory.clock_offset_nanos = off;
            }
        }
        // Anything the main thread sent that vanilla did not send before the next main-thread
        // cause is extra.
        let is_cause = match rec.event {
            Event::PacketIn(p) => !p.off_thread(),
            // Chat/Command records are written inside the Enter key's handler (they mark the call
            // of sendChat/sendCommand); the packet that follows belongs to that key press.
            Event::Input(tape::Input::Chat(_) | tape::Input::Command(_) | tape::Input::UnattendedCommand(_)) => false,
            Event::TickStart { .. } | Event::Input(_) | Event::TickEnd { .. } => true,
            _ => false,
        };
        if is_cause {
            if let Some(c) = &client {
                while let Some(extra) = pend_main.pop_front() {
                    diverge!(out.first_packet_divergence, "{at}: golem sent a packet vanilla did not: {}", describe(c.state(), v, &extra));
                    if !keep_going {
                        return Ok(out);
                    }
                }
            }
        }
        match rec.event {
            Event::PacketIn(p) => {
                out.packets_in += 1;
                if let Some(c) = &mut client {
                    let before = c.decode_errors;
                    c.handle(p.frame);
                    if p.off_thread() {
                        collect!(c, pend_off);
                    } else {
                        collect!(c, pend_main);
                    }
                    if c.decode_errors != before {
                        out.decode_errors += 1;
                        if !quiet {
                            eprintln!("  ✗ {at}: could not decode clientbound frame: {}", c.last_decode_error.clone().unwrap_or_default());
                        }
                    }
                }
            }
            Event::FrameStart { .. } => {
                // the previous frame's handleAccumulatedMovement + render (screens), unless a
                // packet sent by that render already made it happen
                if !frame_rendered {
                    if let Some(c) = client.as_mut().filter(|c| c.play.is_some()) {
                        c.input(&golem_client::input::InputEvent::Frame);
                        collect!(c, pend_main);
                    }
                }
                frame_rendered = false;
            }
            Event::TickEnd { .. } => in_tick = false,
            Event::TickStart { tick } => {
                in_tick = true;
                cur_tick = tick;
                out.ticks += 1;
                if let Some(c) = &mut client {
                    while let Some(call) = c.inventory.take_gui_call() {
                        diverge!(out.first_gui_divergence, "{at}: golem called {} {:?} {:?}, vanilla did not", call.name, call.ints, call.strs);
                    }
                    if loaded_ticks.contains(&tick) {
                        c.player_section_compiled();
                    }
                    c.tick();
                    collect!(c, pend_main);
                }
            }
            Event::PacketOut(p) => {
                // A main-thread packet outside a tick that golem has not sent: after the frame's
                // ticks only the render pass is left in this frame (a screen's onStopHovering).
                if !p.off_thread() && !in_tick && !frame_rendered && pend_main.is_empty() {
                    if let Some(c) = client.as_mut().filter(|c| c.play.is_some()) {
                        c.input(&golem_client::input::InputEvent::Frame);
                        collect!(c, pend_main);
                        frame_rendered = true;
                    }
                }
                out.out_expected += 1;
                let st = proto_state(p.proto);
                if client.is_none() {
                    // First packet of the connection: the handshake. Its host/port are the inputs.
                    let (host, port) = match decode_serverbound(State::Handshake, v, p.frame) {
                        Ok(Serverbound::Handshake(golem_proto::sb::SbHandshakePacket::Intention(i))) => (i.host_name, i.port as u16),
                        _ => return Err("tape does not start with a handshake".into()),
                    };
                    let mut c = Client::new(Config { version: v, host, port, name: name.clone(), uuid, brand: "vanilla".into(),
                        information: parse_client_information(&meta),
                        sensitivity: meta.sensitivity().unwrap_or(0.5),
                        invert_mouse_x: meta.get("opt.invertMouseX") == Some("true"),
                        invert_mouse_y: meta.get("opt.invertMouseY") == Some("true"),
                        auto_jump: meta.get("opt.autoJump") == Some("true"),
                        sprint_window: meta.get("opt.sprintWindow").and_then(|s| s.parse().ok()).unwrap_or(7),
                    });
                    // The key/mouse model's options (crates/client/src/interact/keys.rs).
                    {
                        let on = |k: &str| meta.get(k) == Some("true");
                        let st = &mut c.interact;
                        st.keys.toggles = golem_client::interact::keys::ToggleOptions { toggle_crouch: on("opt.toggleCrouch"), toggle_sprint: on("opt.toggleSprint"), toggle_attack: on("opt.toggleAttack"), toggle_use: on("opt.toggleUse") };
                        st.mouse_wheel_sensitivity = meta.get("opt.mouseWheelSensitivity").and_then(|s| s.parse().ok()).unwrap_or(1.0);
                        st.discrete_mouse_scroll = on("opt.discreteMouseScroll");
                        st.window_active = meta.get("window.focused") != Some("false");
                        for (k, val) in meta.pairs() {
                            if let Some(name) = k.strip_prefix("bind.") {
                                st.keys.set_binding(name, val);
                            }
                        }
                        // The window the screens lay themselves out in (crates/client/src/inventory).
                        let num = |k: &str, d: i32| meta.get(k).and_then(|s| s.parse().ok()).unwrap_or(d);
                        c.inventory.window = golem_client::inventory::Window {
                            screen_width: num("window.screenWidth", 640),
                            screen_height: num("window.screenHeight", 480),
                            gui_width: num("window.guiScaledWidth", 320),
                            gui_height: num("window.guiScaledHeight", 240),
                        };
                        c.inventory.clock_offset_nanos = calibrated.first().map(|x| x.1).unwrap_or(clock_offset_nanos);
                        c.inventory.operator_items_tab = on("opt.operatorItemsTab");
                    }
                    // A tape's server entry is new: the pack prompt waits for the recorded answer.
                    c.session.options.server_packs = golem_client::session::ServerPackStatus::Ask;
                    c.set_time_nanos(rec.nanos as i64);
                    if let Some(wall) = meta.get("time.wallMillis").and_then(|s| s.parse::<i64>().ok()) {
                        c.set_wall_clock_millis(wall + rec.nanos as i64 / 1_000_000);
                    }
                    c.start();
                    collect!((&mut c), pend_off);
                    client = Some(c);
                } else if let Some(c) = client.as_mut() {
                    if st == State::Handshake {
                        // The next connection after a transfer. Its host is what the I/O layer
                        // resolved (vanilla: InetSocketAddress.getHostName()), so it comes from the tape.
                        if let Ok(Serverbound::Handshake(golem_proto::sb::SbHandshakePacket::Intention(i))) = decode_serverbound(State::Handshake, v, p.frame) {
                            if io.transfer.take().is_none() {
                                diverge!(out.first_packet_divergence, "{at}: vanilla opened a new connection, golem was not transferred");
                            }
                            c.start_transfer(&i.host_name, i.port as u16);
                            collect!(c, pend_off);
                        }
                    } else if io.before_packet_out(c, index, p.proto, v, p.frame) {
                        if p.off_thread() {
                            collect!(c, pend_off);
                        } else {
                            collect!(c, pend_main);
                        }
                    }
                }
                let q = if p.off_thread() { &mut pend_off } else { &mut pend_main };
                let next = q.pop_front();
                // A quick-craft run ends at the first packet that is not one of its middle clicks.
                let qc_pair = next.as_ref().and_then(|got| hashed_sets_equal(v, p.frame, got)).filter(|(a, b)| {
                    let mut b2 = b.clone();
                    b2.slot_num = a.slot_num;
                    is_quick_craft_add(a) && is_quick_craft_add(b) && *a == b2
                });
                if let Some((a, b)) = &qc_pair {
                    qc_run.push((a.slot_num, b.slot_num));
                } else if !qc_run.is_empty() {
                    let mut va: Vec<i16> = qc_run.iter().map(|x| x.0).collect();
                    let mut ga: Vec<i16> = qc_run.iter().map(|x| x.1).collect();
                    va.sort_unstable();
                    ga.sort_unstable();
                    if va != ga {
                        diverge!(out.first_packet_divergence, "{at}: quick-craft drag over slots {va:?} in vanilla, {ga:?} in golem");
                    } else if qc_run.iter().any(|x| x.0 != x.1) {
                        *out.set_compared.entry("container_click QUICK_CRAFT slot order (HashSet<Slot> iteration)").or_default() += qc_run.len() as u64;
                    }
                    qc_run.clear();
                }
                match next {
                    Some(got) if qc_pair.is_some() => {
                        let _ = got;
                        out.out_matched += 1;
                    }
                    None => {
                        diverge!(out.first_packet_divergence, "{at}: vanilla sent a packet golem did not: {}", describe(st, v, p.frame));
                        if !keep_going {
                            return Ok(out);
                        }
                    }
                    Some(got) if got == p.frame => out.out_matched += 1,
                    Some(got) => {
                        if let Some(mask) = masked_equal(st, v, p.frame, &got) {
                            *out.masked.entry(mask).or_default() += 1;
                            out.out_matched += 1;
                        } else if hashed_sets_equal(v, p.frame, &got).is_some_and(|(a, b)| a == b) {
                            *out.set_compared.entry("container_click hashed component order (IdentityHashMap)").or_default() += 1;
                            out.out_matched += 1;
                        } else {
                            diverge!(
                                out.first_packet_divergence,
                                "{at}: packet #{} differs\n      vanilla: {}\n      golem:   {}\n      vanilla bytes: {}\n      golem bytes:   {}",
                                p.seq,
                                describe(st, v, p.frame),
                                describe(st, v, &got),
                                hex(p.frame),
                                hex(&got)
                            );
                            if !keep_going {
                                return Ok(out);
                            }
                        }
                    }
                }
            }
            Event::State(s) => {
                if let Some(c) = client.as_mut() {
                    golem_client::inventory::sync(c);
                }
                let (Some(want), Some(c)) = (s.player, &client) else { continue };
                let Some(pl) = &c.play else {
                    diverge!(out.first_state_divergence, "{at}: vanilla has a player, golem has none");
                    continue;
                };
                out.state_checked += 1;
                if out.first_state_divergence.is_some() {
                    continue;
                }
                let g = pl.player.snapshot();
                let bits3 = |a: [f64; 3]| [a[0].to_bits(), a[1].to_bits(), a[2].to_bits()];
                let mut diffs = Vec::new();
                let (gp, gd) = ([g.x, g.y, g.z], [g.dx, g.dy, g.dz]);
                if bits3(want.pos) != bits3(gp) {
                    diffs.push(format!("pos vanilla={:?} golem={:?}", want.pos, gp));
                }
                if bits3(want.delta) != bits3(gd) {
                    diffs.push(format!("delta vanilla={:?} golem={:?}", want.delta, gd));
                }
                if want.y_rot.to_bits() != g.y_rot.to_bits() || want.x_rot.to_bits() != g.x_rot.to_bits() {
                    diffs.push(format!("rot vanilla=({}, {}) golem=({}, {})", want.y_rot, want.x_rot, g.y_rot, g.x_rot));
                }
                use tape::state_flags as sf;
                for (name, bit, ours) in [
                    ("onGround", sf::ON_GROUND, g.on_ground),
                    ("horizontalCollision", sf::HORIZONTAL_COLLISION, g.horizontal_collision),
                    ("verticalCollision", sf::VERTICAL_COLLISION, g.vertical_collision),
                    ("crouching", sf::CROUCHING, g.crouching),
                    ("inWater", sf::IN_WATER, g.in_water),
                    ("inLava", sf::IN_LAVA, g.in_lava),
                    ("flying", sf::ABILITY_FLYING, g.flying),
                ] {
                    if (want.flags & bit != 0) != ours {
                        diffs.push(format!("{name} vanilla={} golem={ours}", want.flags & bit != 0));
                    }
                }
                if want.fall_distance.to_bits() != g.fall_distance.to_bits() {
                    diffs.push(format!("fallDistance vanilla={} golem={}", want.fall_distance, g.fall_distance));
                }
                // Entity state (crates/client/src/entities): the vehicle ridden (getVehicle() id or -1)
                let vehicle = c.entities.player_vehicle().unwrap_or(-1);
                if want.vehicle != vehicle {
                    diffs.push(format!("vehicle vanilla={} golem={vehicle}", want.vehicle));
                }
                // Interaction state (crates/client/src/interact): Minecraft.hitResult bit-exactly,
                // the selected hotbar slot, item use, mouse grab.
                {
                    use golem_client::interact::pick::Hit as GHit;
                    let st = &c.interact;
                    let gbits = st.hit.map(|h| h.location_bits());
                    let same = match (want.hit, st.hit) {
                        (tape::Hit::None, _) => true,
                        (tape::Hit::Miss { at }, Some(GHit::Miss { .. })) => Some(bits3(at)) == gbits,
                        (tape::Hit::Block { pos, face, inside, at }, Some(GHit::Block { pos: gp, direction, inside: gi, .. })) => pos == [gp.x, gp.y, gp.z] && face as usize == direction.ordinal() && inside == gi && Some(bits3(at)) == gbits,
                        (tape::Hit::Entity { id, at }, Some(GHit::Entity { id: gid, .. })) => id == gid && Some(bits3(at)) == gbits,
                        _ => false,
                    };
                    if !same {
                        diffs.push(format!("hitResult vanilla={:?} golem={:?}", want.hit, st.hit));
                    }
                    if want.selected_slot as i32 != c.inventory.selected_slot() {
                        diffs.push(format!("selectedSlot vanilla={} golem={}", want.selected_slot, c.inventory.selected_slot()));
                    }
                    for (name, bit, ours) in [("usingItem", sf::USING_ITEM, pl.player.is_using_item()), ("sprinting", sf::SPRINTING, pl.player.is_sprinting()), ("mouseGrabbed", sf::MOUSE_GRABBED, st.mouse_grabbed), ("screenOpen", sf::SCREEN_OPEN, st.screen_open)] {
                        if (want.flags & bit != 0) != ours {
                            diffs.push(format!("{name} vanilla={} golem={ours}", want.flags & bit != 0));
                        }
                    }
                }
                // Container state (crates/client/src/inventory): open container, state id, the
                // inventory and container contents (hashes of their network encoding), the cursor.
                if c.inventory.containers().is_some() {
                    let inv = &c.inventory;
                    if want.container_id != inv.container_id() || want.container_state_id as i32 != inv.state_id() {
                        diffs.push(format!("container vanilla={}/{} golem={}/{}", want.container_id, want.container_state_id, inv.container_id(), inv.state_id()));
                    }
                    // Up to the order of a stack's enchantments, which the real client keeps in a
                    // hash map over identity-hashed holders (inventory::encodings).
                    match inv.inventory_hash_matches(v, want.inventory_hash) {
                        None => diffs.push("inventory contents".to_owned()),
                        Some(true) => *out.set_compared.entry("State inventory hash: enchantment order (Object2IntOpenHashMap over identity-hashed holders)").or_default() += 1,
                        Some(false) => {}
                    }
                    match inv.container_hash_matches(v, want.container_hash) {
                        None => diffs.push("container contents".to_owned()),
                        Some(true) => *out.set_compared.entry("State container hash: enchantment order (Object2IntOpenHashMap over identity-hashed holders)").or_default() += 1,
                        Some(false) => {}
                    }
                    if want.carried_hash != inv.carried_hash(v) || want.carried_count as i32 != inv.carried().count {
                        diffs.push(format!("carried vanilla={}x golem={:?}", want.carried_count, inv.carried()));
                    }
                }
                if !diffs.is_empty() {
                    diverge!(out.first_state_divergence, "{at}: player state diverges after tick {}: {}", s.tick, diffs.join("; "));
                }
            }
            Event::Input(i) => {
                use golem_client::input::InputEvent as E;
                // A cursor event SDL delivered in the next frame's pollEvents: the previous frame's
                // handleAccumulatedMovement + render come first (see polled_cursor_moves).
                if polled.contains(&index) {
                    out.polled_cursor_moves += 1;
                    if !frame_rendered {
                        if let Some(c) = client.as_mut().filter(|c| c.play.is_some()) {
                            c.input(&golem_client::input::InputEvent::Frame);
                            collect!(c, pend_main);
                        }
                        frame_rendered = true;
                    }
                }
                let strs = |m: tape::Strs| m.map(|s| s.to_owned()).collect::<Vec<String>>();
                let ev = match i {
                    tape::Input::Key { action, key, mods, mappings, .. } => Some(E::Key { action: if action == tape::REPEAT_SDL { 2 } else { action }, key, mods, mappings: strs(mappings) }),
                    tape::Input::Char { codepoint } => Some(E::Char { codepoint }),
                    tape::Input::MouseButton { action, button, mods, x, y, mappings, nanos, .. } => {
                        // the clock onButton reads for the double-click rule
                        if let (Some(n), Some(c)) = (nanos, client.as_mut()) {
                            c.inventory.clock_offset_nanos = n - rec.nanos as i64;
                        }
                        Some(E::MouseButton { action, button, mods, x, y, mappings: strs(mappings) })
                    }
                    tape::Input::Scroll { dx, dy } => Some(E::Scroll { dx, dy }),
                    tape::Input::Turn { dx, dy, smooth_camera, scoping, .. } => Some(E::Turn { dx, dy, smooth_camera, scoping }),
                    tape::Input::Focus { focused } => Some(E::Focus { focused }),
                    tape::Input::Chat(s) => Some(E::Chat(s.to_owned())),
                    tape::Input::Command(s) => Some(E::Command(s.to_owned())),
                    tape::Input::UnattendedCommand(s) => Some(E::UnattendedCommand(s.to_owned())),
                    // The cursor position (screens hover, drag and click by it).
                    tape::Input::MouseMove { x, y, .. } | tape::Input::MouseMoveRel { x, y, .. } => Some(E::MouseMove { x, y }),
                    tape::Input::Unknown { .. } => None,
                };
                // The chat screen's Enter already called sendChat/sendCommand in golem; the tape's
                // record of that call is then a check, not a second input.
                let mut ev = ev;
                if let (Some(E::Chat(_) | E::Command(_)), Some(c)) = (&ev, client.as_mut()) {
                    use golem_client::chat::Submitted;
                    if let Some(sub) = c.chat.take_screen_submission() {
                        let same = match (&sub, ev.as_ref().unwrap()) {
                            (Submitted::Chat(a), E::Chat(b)) | (Submitted::Command(a), E::Command(b)) => a == b,
                            _ => false,
                        };
                        if !same {
                            diverge!(out.first_packet_divergence, "{at}: chat screen submitted {sub:?}, vanilla {:?}", ev.as_ref().unwrap());
                            if !keep_going {
                                return Ok(out);
                            }
                        }
                        ev = None;
                    } else if c.chat.screen_text().is_some() {
                        diverge!(out.first_packet_divergence, "{at}: vanilla's chat screen submitted {:?}, golem's is still open with {:?}", ev.as_ref().unwrap(), c.chat.screen_text());
                        if !keep_going {
                            return Ok(out);
                        }
                    }
                }
                if let (Some(ev), Some(c)) = (ev, client.as_mut()) {
                    let handled = c.input(&ev);
                    collect!(c, pend_main);
                    if !handled {
                        let kind = format!("{ev:?}");
                        let kind = kind.split([' ', '(', '{']).next().unwrap_or("?").to_owned();
                        *out.unsupported_inputs.entry(kind).or_default() += 1;
                    }
                }
            }
            Event::Gui(g) => {
                use golem_client::input::InputEvent as E;
                // Calls the inventory module makes itself from raw input: compare, never replay.
                if let (tape::Gui::Action { name, ints, strs }, Some(c)) = (&g, client.as_mut()) {
                    if INVENTORY_ACTIONS.contains(name) {
                        let ints: Vec<i64> = ints.clone().map(|v| v as i64).collect();
                        let strs: Vec<String> = strs.clone().map(|s| s.to_owned()).collect();
                        // quickCraftToSlots iterates a HashSet<Slot>: its middle calls are compared
                        // as a multiset of slots (see is_quick_craft_add).
                        let qc_add = |name: &str, ints: &[i64]| name == "containerInput" && ints.len() == 4 && ints[3] == 5 && ints[2] & 3 == 1;
                        let call = c.inventory.take_gui_call();
                        let golem_qc = call.as_ref().is_some_and(|g| qc_add(g.name, &g.ints));
                        if qc_add(name, &ints) && golem_qc {
                            let g = call.unwrap();
                            qc_calls.push((ints[1], g.ints[1]));
                            continue;
                        }
                        if !qc_calls.is_empty() {
                            let mut a: Vec<i64> = qc_calls.iter().map(|x| x.0).collect();
                            let mut b: Vec<i64> = qc_calls.iter().map(|x| x.1).collect();
                            a.sort_unstable();
                            b.sort_unstable();
                            if a != b {
                                diverge!(out.first_gui_divergence, "{at}: quick-craft calls over slots {a:?} in vanilla, {b:?} in golem");
                            }
                            qc_calls.clear();
                        }
                        match call {
                            None => diverge!(out.first_gui_divergence, "{at}: vanilla called {name} {ints:?} {strs:?}, golem did not"),
                            Some(call) => {
                                // creativeItemAdd/Drop also carry ItemStack.hashItemAndComponents, which
                                // hashes Item object identity: compare the leading ints only.
                                let n = call.ints.len().min(ints.len());
                                let same = call.name == *name && call.ints[..n] == ints[..n] && (call.strs == strs || call.strs.is_empty());
                                if !same {
                                    diverge!(out.first_gui_divergence, "{at}: vanilla called {name} {ints:?} {strs:?}, golem {} {:?} {:?}", call.name, call.ints, call.strs);
                                }
                            }
                        }
                        for m in c.inventory.take_mismatches() {
                            diverge!(out.first_gui_divergence, "{at}: {m}");
                        }
                        if !keep_going && out.first_gui_divergence.is_some() {
                            return Ok(out);
                        }
                        continue;
                    }
                }
                let ev = match g {
                    tape::Gui::Screen { class, container, title } => Some(E::Screen { class: class.to_owned(), container, title: title.to_owned() }),
                    tape::Gui::Action { name, ints, strs } => Some(E::Gui { name: name.to_owned(), ints: ints.map(|v| v as i64).collect(), strs: strs.map(|s| s.to_owned()).collect() }),
                    tape::Gui::Unknown { .. } => None,
                };
                if let (Some(ev), Some(c)) = (ev, client.as_mut()) {
                    let handled = c.input(&ev);
                    collect!(c, pend_main);
                    if !handled {
                        if let E::Gui { name, .. } = &ev {
                            *out.unsupported_inputs.entry(format!("Gui:{name}")).or_default() += 1;
                        }
                    }
                }
            }
            _ => {}
        }
        if let Some(c) = client.as_mut() {
            for m in c.inventory.take_mismatches() {
                diverge!(out.first_gui_divergence, "{at}: {m}");
            }
            if !keep_going && out.first_gui_divergence.is_some() {
                return Ok(out);
            }
        }
    }
    out.answered = std::mem::take(&mut io.answered);
    for (q, which) in [(&pend_main, "main thread"), (&pend_off, "netty thread")] {
        for extra in q.iter() {
            diverge!(out.first_packet_divergence, "end of tape: golem sent a packet vanilla did not ({which}): {}", describe(State::Play, v, extra));
        }
    }
    Ok(out)
}

fn main() {
    let mut keep_going = false;
    let mut quiet = false;
    let mut tapes = Vec::new();
    for a in std::env::args().skip(1) {
        match a.as_str() {
            "--all" => keep_going = true,
            "--quiet" => quiet = true,
            _ => tapes.push(a),
        }
    }
    if tapes.is_empty() {
        eprintln!("usage: golem-verify [--all] [--quiet] <tape>...");
        std::process::exit(2);
    }
    let mut failed = 0;
    for path in &tapes {
        println!("{path}");
        match verify(path, keep_going, quiet) {
            Err(e) => {
                println!("  ERROR {e}");
                failed += 1;
            }
            Ok(o) => {
                println!(
                    "  {}  ticks={} in={} out: {}/{} identical ({} via masks)  state: {} ticks compared",
                    if o.passed() { "PASS" } else { "FAIL" },
                    o.ticks,
                    o.packets_in,
                    o.out_matched,
                    o.out_expected,
                    o.masked.values().sum::<u64>(),
                    o.state_checked
                );
                for (m, n) in &o.masked {
                    println!("  masked {n}× {m}");
                }
                for (m, n) in &o.set_compared {
                    println!("  compared as sets {n}× {m}");
                }
                for (m, n) in &o.answered {
                    println!("  answered {n}× {m}");
                }
                if o.polled_cursor_moves > 0 {
                    println!("  replayed after the previous frame's render {}× cursor move from SDL pollEvents", o.polled_cursor_moves);
                }
                if !o.unsupported_inputs.is_empty() {
                    println!("  inputs not replayed yet: {:?}", o.unsupported_inputs);
                }
                if let Some(d) = &o.first_packet_divergence {
                    println!("  first packet divergence: {d}");
                }
                if let Some(d) = &o.first_state_divergence {
                    println!("  first state divergence: {d}");
                }
                if let Some(d) = &o.first_gui_divergence {
                    println!("  first gui divergence: {d}");
                }
                if o.decode_errors > 0 {
                    println!("  clientbound decode errors: {}", o.decode_errors);
                }
                if !o.passed() {
                    failed += 1;
                }
            }
        }
    }
    std::process::exit(if failed > 0 { 1 } else { 0 });
}
