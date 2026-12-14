//! Behaviours built only from input events: keys go down and up, the mouse moves in whole
//! counts. Nothing here touches the player's position or rotation; an action can only do what a
//! hand on a keyboard and mouse can.
//!
//! Actions run one after another per bot (`Runner`), stepped at the start of each frame the bot
//! runs, before that frame's ticks.

use crate::bot::{BotCore, Cx, Event};
use crate::mouse::{counts_to, MousePlan};
use golem_client::input::InputEvent;

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Hold a key mapping down for a number of client ticks, then release it.
    Hold { mapping: String, ticks: u32 },
    /// Hold several keys at once for a number of ticks (e.g. forward + sprint + jump).
    HoldMany { mappings: Vec<String>, ticks: u32 },
    /// Do nothing for a number of ticks.
    Wait { ticks: u32 },
    /// Move the mouse by raw counts, as one hand movement.
    TurnBy { dx: i64, dy: i64 },
    /// Turn to a yaw/pitch (degrees) with a mouse movement; lands on the nearest rotation a
    /// mouse can reach at this sensitivity.
    TurnTo { yaw: f32, pitch: f32 },
    /// Look at a point in the world.
    LookAt { x: f64, y: f64, z: f64 },
    /// Look at an entity's eye height (from the observer's table).
    LookAtEntity { id: i32 },
    /// Walk in a straight line to (x, z): turn towards it, hold forward, steer with small mouse
    /// corrections, let go in time to stop there.
    WalkTo { x: f64, z: f64, sprint: bool, tolerance: f64 },
    /// One jump (space for two ticks).
    Jump,
    /// Type a chat message / a command (without the slash), as the chat screen submits them.
    Chat(String),
    Command(String),
    /// A raw input event.
    Input(InputEvent),
    /// Replay a recorded session's inputs, tick by tick (replay.rs). Server console steps come
    /// out as `Event::ServerCommand` for the controller.
    Replay(crate::replay::Replay),
    /// The same, started tick-exactly by the server: wait for a chat line containing `marker`
    /// (sent by the GolemSync plugin, tools/grim/golemsync, which also runs the console steps on
    /// their recorded ticks), start with the next tick; no `ServerCommand` events.
    ReplaySynced { replay: crate::replay::Replay, marker: String },
    /// Random play for a number of ticks, like the lab's script fuzzer without its inventory
    /// part: movement keys, jump, sprint, sneak, optionally attack/use, hotbar keys and the
    /// wheel, and a damped random walk of the mouse in whole counts with occasional flicks.
    Fuzz { seed: u64, ticks: u32, combat: bool },
    /// Click slot `slot` of the open screen's menu as a hand does: move the cursor there (shift
    /// held for a shift-click), press, release on the next tick (`inventory::slot_window_pos`).
    ClickSlot { slot: usize, button: usize, shift: bool },
    /// Click a widget of the open screen by name ("Done", "Respawn", "page_forward", "name",
    /// "tab:search", ... see `golem_client::inventory::widgets`), the same way.
    ClickWidget { name: String, button: usize },
}

/// The fuzzer's state (lives in the active action).
#[derive(Default)]
struct FuzzState {
    rng: u64,
    vx: f64,
    vy: f64,
    last_tick: Option<u64>,
}

impl FuzzState {
    fn next(&mut self) -> f64 {
        // SplitMix64
        self.rng = self.rng.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.rng;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }
}

enum Stage {
    Fresh,
    Running,
    /// WalkTo: forward released, waiting to come to rest.
    Stopping,
}

struct Active {
    id: u64,
    action: Action,
    stage: Stage,
    start_tick: u64,
    held: Vec<String>,
    /// WalkTo progress tracking.
    best_dist: f64,
    best_tick: u64,
    retries: u32,
    /// Replay: next step.
    pos: usize,
    /// Events the step produced (emitted by the runner, which has the shard context).
    emits: Vec<Event>,
    fuzz: FuzzState,
    /// ReplaySynced: the marker was seen and the replay runs; `sync_seq`: chat seq at the start.
    synced: bool,
    sync_seq: u64,
}

enum Step {
    Running,
    Done,
    Failed(String),
}

#[derive(Default)]
pub struct Runner {
    queue: std::collections::VecDeque<(u64, Action)>,
    cur: Option<Active>,
    next_id: u64,
    /// Ids of the most recently finished actions with their outcome.
    finished: std::collections::VecDeque<(u64, bool, String)>,
}

/// Yaw (degrees, Minecraft convention: 0 = +Z, 90 = -X) that faces from (x0,z0) to (x1,z1).
pub fn yaw_towards(x0: f64, z0: f64, x1: f64, z1: f64) -> f32 {
    (-(x1 - x0).atan2(z1 - z0)).to_degrees() as f32
}

/// Yaw and pitch that look from an eye position at a point.
pub fn look_angles(eye: [f64; 3], to: [f64; 3]) -> (f32, f32) {
    let (dx, dy, dz) = (to[0] - eye[0], to[1] - eye[1], to[2] - eye[2]);
    let h = (dx * dx + dz * dz).sqrt();
    (yaw_towards(eye[0], eye[2], to[0], to[2]), (-(dy.atan2(h))).to_degrees() as f32)
}

fn wrap_deg(mut d: f32) -> f32 {
    d %= 360.0;
    if d >= 180.0 {
        d -= 360.0;
    }
    if d < -180.0 {
        d += 360.0;
    }
    d
}

impl Runner {
    /// Queue an action; returns its id (reported in `Event::ActionDone`).
    pub fn push(&mut self, a: Action) -> u64 {
        self.next_id += 1;
        self.queue.push_back((self.next_id, a));
        self.next_id
    }
    pub fn is_active(&self) -> bool {
        self.cur.is_some() || !self.queue.is_empty()
    }
    /// Does the runner need the very next frame (rather than the next frame with a tick)?
    pub fn wants_frames(&self) -> bool {
        // A fresh action must start promptly; a running one only reacts to ticks and to the end
        // of its mouse movement, and the bot already runs every frame while the mouse moves.
        match &self.cur {
            None => !self.queue.is_empty(),
            Some(a) => matches!(a.stage, Stage::Fresh),
        }
    }
    pub fn is_finished(&self, id: u64) -> bool {
        self.finished.iter().any(|f| f.0 == id)
    }
    pub fn outcome(&self, id: u64) -> Option<(bool, &str)> {
        self.finished.iter().find(|f| f.0 == id).map(|f| (f.1, f.2.as_str()))
    }
    pub fn pending(&self) -> usize {
        self.queue.len() + self.cur.is_some() as usize
    }

    fn finish(&mut self, bot: &mut BotCore, cx: &mut Cx, ok: bool, detail: String) {
        if let Some(a) = self.cur.take() {
            for m in &a.held {
                bot.key(m, false);
            }
            if self.finished.len() == 64 {
                self.finished.pop_front();
            }
            self.finished.push_back((a.id, ok, detail.clone()));
            bot.emit(cx, Event::ActionDone { id: a.id, ok, detail });
        }
    }

    /// Drop everything, releasing held keys.
    pub fn abort(&mut self, bot: &mut BotCore, cx: &mut Cx, why: &str) {
        self.finish(bot, cx, false, why.to_owned());
        while let Some((id, _)) = self.queue.pop_front() {
            self.finished.push_back((id, false, why.to_owned()));
            if self.finished.len() > 64 {
                self.finished.pop_front();
            }
            bot.emit(cx, Event::ActionDone { id, ok: false, detail: why.to_owned() });
        }
    }

    pub(crate) fn step(&mut self, bot: &mut BotCore, cx: &mut Cx) {
        // Several instantaneous actions may complete in one frame.
        for _ in 0..16 {
            if self.cur.is_none() {
                let Some((id, action)) = self.queue.pop_front() else { return };
                self.cur = Some(Active { id, action, stage: Stage::Fresh, start_tick: bot.ticks, held: Vec::new(), best_dist: f64::MAX, best_tick: bot.ticks, retries: 0, pos: 0, emits: Vec::new(), fuzz: FuzzState::default(), synced: false, sync_seq: bot.obs.chat_seq });
            }
            let a = self.cur.as_mut().unwrap();
            let r = step_one(a, bot);
            for ev in a.emits.drain(..) {
                bot.emit(cx, ev);
            }
            match r {
                Step::Running => return,
                Step::Done => self.finish(bot, cx, true, String::new()),
                Step::Failed(why) => self.finish(bot, cx, false, why),
            }
        }
    }
}

fn press(a: &mut Active, bot: &mut BotCore, mapping: &str) {
    if !a.held.iter().any(|m| m == mapping) {
        bot.key(mapping, true);
        a.held.push(mapping.to_owned());
    }
}
fn release(a: &mut Active, bot: &mut BotCore, mapping: &str) {
    if let Some(i) = a.held.iter().position(|m| m == mapping) {
        a.held.swap_remove(i);
        bot.key(mapping, false);
    }
}

/// Start a mouse movement towards a rotation. Returns false when already as close as a mouse gets.
fn aim(bot: &mut BotCore, yaw: f32, pitch: f32) -> bool {
    let Some(pl) = &bot.client.play else { return false };
    let cfg = &bot.client.cfg;
    let (cx, cy) = counts_to(pl.player.get_y_rot(), pl.player.get_x_rot(), yaw, pitch, cfg.sensitivity, cfg.invert_mouse_x, cfg.invert_mouse_y);
    if (cx, cy) == (0, 0) {
        return false;
    }
    let plan = MousePlan::new(cx, cy, &mut bot.rng);
    bot.mouse_plan(plan);
    true
}

fn step_one(a: &mut Active, bot: &mut BotCore) -> Step {
    let elapsed = bot.ticks - a.start_tick;
    let fresh = matches!(a.stage, Stage::Fresh);
    if fresh {
        a.stage = Stage::Running;
        a.start_tick = bot.ticks;
    }
    match a.action.clone() {
        Action::Input(ev) => {
            bot.input(ev);
            Step::Done
        }
        Action::Chat(s) => {
            bot.input(InputEvent::Chat(s));
            Step::Done
        }
        Action::Command(s) => {
            bot.input(InputEvent::Command(s));
            Step::Done
        }
        Action::Wait { ticks } => {
            if !fresh && elapsed >= ticks as u64 {
                Step::Done
            } else {
                Step::Running
            }
        }
        Action::Hold { mapping, ticks } => hold(a, bot, &[mapping], ticks, fresh, elapsed),
        Action::HoldMany { mappings, ticks } => hold(a, bot, &mappings, ticks, fresh, elapsed),
        Action::Jump => hold(a, bot, &["key.jump".to_owned()], 2, fresh, elapsed),
        Action::TurnBy { dx, dy } => {
            if fresh {
                let plan = MousePlan::new(dx, dy, &mut bot.rng);
                bot.mouse_plan(plan);
                return Step::Running;
            }
            if bot.mouse_plan.is_none() {
                Step::Done
            } else {
                Step::Running
            }
        }
        Action::TurnTo { yaw, pitch } => turn(bot, fresh, yaw, pitch),
        Action::LookAt { x, y, z } => {
            let Some(pl) = &bot.client.play else { return Step::Failed("not in a world".into()) };
            let e = pl.player.get_eye_position();
            let (yaw, pitch) = look_angles([e.x, e.y, e.z], [x, y, z]);
            turn(bot, fresh, yaw, pitch)
        }
        Action::LookAtEntity { id } => {
            let Some(e) = bot.obs.entities.get(&id) else { return Step::Failed(format!("no entity {id}")) };
            let target = [e.pos[0], e.pos[1] + 1.0, e.pos[2]];
            let Some(pl) = &bot.client.play else { return Step::Failed("not in a world".into()) };
            let eye = pl.player.get_eye_position();
            let (yaw, pitch) = look_angles([eye.x, eye.y, eye.z], target);
            turn(bot, fresh, yaw, pitch)
        }
        Action::WalkTo { x, z, sprint, tolerance } => walk(a, bot, x, z, sprint, tolerance, fresh),
        Action::Fuzz { seed, ticks, combat } => fuzz(a, bot, seed, ticks, combat, fresh, elapsed),
        Action::ClickSlot { slot, button, shift } => {
            let at = bot.client.inventory.slot_window_pos(slot);
            click(a, bot, at, button, shift, || format!("no slot {slot} on this screen"))
        }
        Action::ClickWidget { name, button } => {
            let at = golem_client::inventory::widgets(&bot.client).into_iter().find(|w| w.name == name).map(|w| (w.x, w.y));
            click(a, bot, at, button, false, || format!("no widget {name:?} on this screen"))
        }

        Action::ReplaySynced { replay: r, marker } => {
            use crate::replay::ReplayStep;
            if !a.synced {
                let seen = bot.obs.chat.iter().any(|l| l.seq >= a.sync_seq && l.text.contains(marker.as_str()));
                if !seen {
                    return Step::Running;
                }
                a.synced = true;
                a.start_tick = bot.ticks;
                a.pos = 0;
            }
            let rel = bot.ticks - a.start_tick;
            let steps = &r.0.steps;
            while a.pos < steps.len() && steps[a.pos].0 as u64 <= rel {
                match &steps[a.pos].1 {
                    ReplayStep::Input(ev) => bot.input(ev.clone()),
                    ReplayStep::Mouse(dx, dy) => bot.mouse_move(*dx, *dy),
                    ReplayStep::Server(_) => {} // the server runs it (GolemSync)
                }
                a.pos += 1;
            }
            if a.pos >= steps.len() && rel >= r.0.ticks as u64 {
                Step::Done
            } else {
                Step::Running
            }
        }
        Action::Replay(r) => {
            use crate::replay::ReplayStep;
            // The next tick this bot runs, relative to the replay's start.
            let rel = bot.ticks - a.start_tick;
            let steps = &r.0.steps;
            while a.pos < steps.len() && steps[a.pos].0 as u64 <= rel {
                match &steps[a.pos].1 {
                    ReplayStep::Input(ev) => bot.input(ev.clone()),
                    ReplayStep::Mouse(dx, dy) => bot.mouse_move(*dx, *dy),
                    ReplayStep::Server(cmd) => a.emits.push(Event::ServerCommand { command: cmd.clone(), recorded_player: r.0.player.clone() }),
                }
                a.pos += 1;
            }
            if a.pos >= steps.len() && rel >= r.0.ticks as u64 {
                Step::Done
            } else {
                Step::Running
            }
        }
    }
}

fn fuzz(a: &mut Active, bot: &mut BotCore, seed: u64, ticks: u32, combat: bool, fresh: bool, elapsed: u64) -> Step {
    if fresh {
        a.fuzz.rng = seed;
    }
    if elapsed >= ticks as u64 {
        return Step::Done; // `finish` releases what is held
    }
    // Once per client tick.
    if a.fuzz.last_tick == Some(bot.ticks) {
        return Step::Running;
    }
    a.fuzz.last_tick = Some(bot.ticks);
    let toggle = |a: &mut Active, bot: &mut BotCore, m: &str, down: f64, up: f64| {
        let r = a.fuzz.next();
        if a.held.iter().any(|h| h == m) {
            if r < up {
                release(a, bot, m);
            }
        } else if r < down {
            press(a, bot, m);
        }
    };
    for m in ["key.forward", "key.back", "key.left", "key.right"] {
        let fwd = m == "key.forward";
        toggle(a, bot, m, if fwd { 0.08 } else { 0.02 }, if fwd { 0.02 } else { 0.08 });
    }
    toggle(a, bot, "key.jump", 0.04, 0.25);
    toggle(a, bot, "key.sprint", 0.03, 0.03);
    toggle(a, bot, "key.sneak", 0.01, 0.08);
    if combat {
        toggle(a, bot, "key.attack", 0.03, 0.10);
        toggle(a, bot, "key.use", 0.02, 0.12);
    }
    let x = a.fuzz.next();
    if x < 0.02 {
        let k = format!("key.hotbar.{}", 1 + (a.fuzz.next() * 9.0) as u32 % 9);
        bot.key(&k, true);
        bot.key(&k, false);
    } else if x < 0.03 {
        let dy = if a.fuzz.next() < 0.5 { 1.0 } else { -1.0 };
        bot.input(InputEvent::Scroll { dx: 0.0, dy });
    }
    // Mouse: damped random walk in whole counts, drifting back towards the horizon.
    let f = &mut a.fuzz;
    f.vx = f.vx * 0.85 + (f.next() - 0.5) * 14.0;
    f.vy = f.vy * 0.80 + (f.next() - 0.5) * 6.0;
    if let Some(pl) = &bot.client.play {
        f.vy -= pl.player.get_x_rot() as f64 * 0.02;
    }
    if f.next() < 0.01 {
        f.vx += (f.next() - 0.5) * 300.0;
    }
    if f.next() < 0.01 {
        f.vy += (f.next() - 0.5) * 120.0;
    }
    let (dx, dy) = (f.vx.round(), f.vy.round());
    if dx != 0.0 || dy != 0.0 {
        bot.mouse_move(dx, dy);
    }
    Step::Running
}

/// Cursor to `at` (shift held for a shift-click), press, then release on the next tick.
fn click(a: &mut Active, bot: &mut BotCore, at: Option<(f64, f64)>, button: usize, shift: bool, missing: impl Fn() -> String) -> Step {
    let v = bot.cfg.version;
    let Some((x, y)) = at else {
        return if a.pos == 0 { Step::Failed(missing()) } else { Step::Done };
    };
    let mods = shift as u32;
    // One stage per tick: cursor (and shift), press, release (and shift up).
    if a.pos > 0 && a.fuzz.last_tick == Some(bot.ticks) {
        return Step::Running;
    }
    a.fuzz.last_tick = Some(bot.ticks);
    match a.pos {
        0 => {
            if shift {
                press(a, bot, "key.sneak");
            }
            bot.input(InputEvent::MouseMove { x, y });
        }
        1 => bot.input(crate::keys::button_event(v, button, true, mods, x, y)),
        _ => {
            bot.input(crate::keys::button_event(v, button, false, mods, x, y));
            if shift {
                release(a, bot, "key.sneak");
            }
            return Step::Done;
        }
    }
    a.pos += 1;
    Step::Running
}

fn hold(a: &mut Active, bot: &mut BotCore, mappings: &[String], ticks: u32, fresh: bool, elapsed: u64) -> Step {
    if fresh {
        for m in mappings {
            press(a, bot, m);
        }
        return Step::Running;
    }
    if elapsed >= ticks as u64 {
        Step::Done // `finish` releases what is held
    } else {
        Step::Running
    }
}

fn turn(bot: &mut BotCore, fresh: bool, yaw: f32, pitch: f32) -> Step {
    if fresh {
        return if aim(bot, yaw, pitch) { Step::Running } else { Step::Done };
    }
    if bot.mouse_plan.is_none() {
        Step::Done
    } else {
        Step::Running
    }
}

fn walk(a: &mut Active, bot: &mut BotCore, x: f64, z: f64, sprint: bool, tolerance: f64, fresh: bool) -> Step {
    let Some(pl) = &bot.client.play else { return Step::Failed("not in a world".into()) };
    let p = &pl.player;
    let (px, pz) = (p.get_x(), p.get_z());
    let v = p.get_delta_movement();
    let speed = (v.x * v.x + v.z * v.z).sqrt();
    let dist = ((x - px) * (x - px) + (z - pz) * (z - pz)).sqrt();
    let yaw = p.get_y_rot();
    let pitch = p.get_x_rot();
    let want_yaw = yaw_towards(px, pz, x, z);
    let err = wrap_deg(want_yaw - yaw).abs();
    let ticks = bot.ticks;
    let tolerance = tolerance.max(0.05);

    if fresh {
        a.best_dist = dist;
        a.best_tick = ticks;
        if dist <= tolerance {
            return Step::Done;
        }
        aim(bot, want_yaw, pitch);
        return Step::Running;
    }
    if dist < a.best_dist - 0.01 {
        a.best_dist = dist;
        a.best_tick = ticks;
    }
    match a.stage {
        Stage::Stopping => {
            if speed < 0.003 {
                if dist <= tolerance || a.retries >= 4 {
                    return if dist <= tolerance.max(0.35) { Step::Done } else { Step::Failed(format!("stopped {dist:.2} blocks away")) };
                }
                // Short of (or past) the mark: line up again and nudge.
                a.retries += 1;
                a.stage = Stage::Running;
                a.best_dist = dist;
                a.best_tick = ticks;
                aim(bot, want_yaw, pitch);
            }
            Step::Running
        }
        _ => {
            if ticks - a.best_tick > 60 {
                return Step::Failed(format!("stuck {dist:.2} blocks away"));
            }
            // Ground friction carries a walking player on after the key is released: each tick
            // keeps about 0.546 of the speed, so the slide is speed * 0.546 / (1 - 0.546).
            let slide = speed * 1.2;
            if dist <= slide + tolerance * 0.5 {
                release(a, bot, "key.forward");
                release(a, bot, "key.sprint");
                a.stage = Stage::Stopping;
                return Step::Running;
            }
            let moving_mouse = bot.mouse_plan.is_some();
            if err > 25.0 {
                // Facing too far off to walk: stop pushing until the turn is done.
                release(a, bot, "key.forward");
                if !moving_mouse {
                    aim(bot, want_yaw, pitch);
                }
            } else {
                if sprint && dist > 3.0 {
                    press(a, bot, "key.sprint");
                } else {
                    release(a, bot, "key.sprint");
                }
                press(a, bot, "key.forward");
                // Steer: a correction is worth making once the aim is off by more than the
                // angle the tolerance subtends from here.
                let allowed = ((tolerance * 0.5 / dist.max(0.5)).atan().to_degrees() as f32).max(0.3);
                if !moving_mouse && err > allowed {
                    aim(bot, want_yaw, pitch);
                }
            }
            Step::Running
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn yaw_convention() {
        assert!((yaw_towards(0.0, 0.0, 0.0, 5.0) - 0.0).abs() < 1e-4); // +Z is yaw 0
        assert!((yaw_towards(0.0, 0.0, -5.0, 0.0) - 90.0).abs() < 1e-4); // -X is yaw 90
        assert!((yaw_towards(0.0, 0.0, 5.0, 0.0) + 90.0).abs() < 1e-4);
        let (y, p) = look_angles([0.0, 1.62, 0.0], [0.0, 0.62, 1.0]);
        assert!(y.abs() < 1e-4 && (p - 45.0).abs() < 1e-3);
    }
}
