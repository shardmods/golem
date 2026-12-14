//! A recorded session's inputs, replayed by a live bot: the keys, buttons, characters, scrolls and
//! mouse turns the real client consumed (`golem::tape` `Input` records), tick by tick from the
//! script's start, plus the script's out-of-band server console commands (`Note "script: server
//! ..."`), which the controller issues (they arrive as `Event::ServerCommand`).
//!
//! Each input is assigned to the client tick it preceded: the lab injects keys, buttons,
//! characters and scrolls just before a tick, and a frame's mouse turn after that frame's ticks,
//! i.e. before the next one. A live bot gets a tick's inputs at the start of the frame that runs
//! that tick; when one frame runs two ticks, the second tick's inputs arrive one tick early (the
//! driver delivers input at frame boundaries, as a window system does).

use golem::tape::{self, Event, Tape};
use golem_client::input::InputEvent;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub enum ReplayStep {
    Input(InputEvent),
    /// Raw mouse counts for this frame's turn.
    Mouse(f64, f64),
    /// A server console command the script ran (player names as recorded).
    Server(String),
}

#[derive(Debug, PartialEq)]
pub struct ReplayScript {
    /// (tick relative to the script start, step), in order.
    pub steps: Vec<(u32, ReplayStep)>,
    /// Ticks from the script start to the end of the tape.
    pub ticks: u32,
    /// The recorded player's name (to rewrite server commands for another player).
    pub player: String,
}

/// Shared, cheap to clone; compares by identity.
#[derive(Clone)]
pub struct Replay(pub Arc<ReplayScript>);

impl PartialEq for Replay {
    fn eq(&self, o: &Replay) -> bool {
        Arc::ptr_eq(&self.0, &o.0)
    }
}
impl std::fmt::Debug for Replay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Replay({} steps, {} ticks)", self.0.steps.len(), self.0.ticks)
    }
}

impl ReplayScript {
    pub fn from_tape(bytes: &[u8]) -> Result<ReplayScript, String> {
        let t = Tape::new(bytes).map_err(|e| format!("{e:?}"))?;
        let player = t.meta().and_then(|m| m.get("player.name")).unwrap_or("golem").to_owned();
        let mut start: Option<i64> = None;
        let mut pending: Vec<ReplayStep> = Vec::new();
        let mut steps = Vec::new();
        let mut last_tick = 0i64;
        for rec in t.records() {
            let rec = rec.map_err(|e| format!("{e:?}"))?;
            match rec.event {
                Event::Note(n) => {
                    if let Some(rest) = n.strip_prefix("script-start tick=") {
                        let num: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
                        start = num.parse().ok();
                        pending.clear();
                    } else if let Some(cmd) = n.strip_prefix("script: server ") {
                        pending.push(ReplayStep::Server(cmd.to_owned()));
                    }
                }
                Event::Input(i) if start.is_some() => {
                    use tape::Input as I;
                    let strs = |m: tape::Strs| m.map(|s| s.to_owned()).collect::<Vec<String>>();
                    let ev = match i {
                        I::Key { action, key, mods, mappings, .. } => Some(InputEvent::Key { action: if action == tape::REPEAT_SDL { 2 } else { action }, key, mods, mappings: strs(mappings) }),
                        I::Char { codepoint } => Some(InputEvent::Char { codepoint }),
                        I::MouseButton { action, button, mods, x, y, mappings, .. } => Some(InputEvent::MouseButton { action, button, mods, x, y, mappings: strs(mappings) }),
                        I::Scroll { dx, dy } => Some(InputEvent::Scroll { dx, dy }),
                        I::Focus { focused } => Some(InputEvent::Focus { focused }),
                        I::MouseMove { x, y, .. } | I::MouseMoveRel { x, y, .. } => Some(InputEvent::MouseMove { x, y }),
                        I::Turn { dx, dy, .. } => {
                            pending.push(ReplayStep::Mouse(dx, dy));
                            None
                        }
                        // What the chat screen submitted: the raw keys already did it.
                        I::Chat(_) | I::Command(_) | I::UnattendedCommand(_) | I::Unknown { .. } => None,
                    };
                    if let Some(ev) = ev {
                        pending.push(ReplayStep::Input(ev));
                    }
                }
                Event::TickStart { tick } => {
                    last_tick = tick as i64;
                    if let Some(s) = start {
                        let rel = (tick as i64 - s).max(0) as u32;
                        steps.extend(pending.drain(..).map(|p| (rel, p)));
                    }
                }
                _ => {}
            }
        }
        let start = start.ok_or("the tape has no script-start note")?;
        let ticks = (last_tick - start).max(0) as u32;
        steps.extend(pending.drain(..).map(|p| (ticks, p)));
        Ok(ReplayScript { steps, ticks, player })
    }
}
