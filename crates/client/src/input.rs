//! Inputs as vanilla receives them: the same events a tape records (`recorder/TAPE.md`), so a
//! tape replays 1:1 and a live controller drives golem through exactly the paths a human's
//! keyboard and mouse take.

/// One input event. Key and mouse-button events carry the names of the `KeyMapping`s bound to
/// the physical key (e.g. `key.forward`), which is what vanilla's `KeyMapping.set/click` act on.
#[derive(Clone, Debug, PartialEq)]
pub enum InputEvent {
    /// `KeyboardHandler.keyPress`. `action`: 0 release, 1 press, 2 repeat.
    Key { action: u8, key: i32, mods: u32, mappings: Vec<String> },
    /// `KeyboardHandler.charTyped`.
    Char { codepoint: u32 },
    /// `MouseHandler.onButton`. `x`/`y` are window cursor coordinates.
    MouseButton { action: u8, button: u32, mods: u32, x: f64, y: f64, mappings: Vec<String> },
    /// `MouseHandler.onMove`: the cursor moved to window coordinates `x`/`y`.
    MouseMove { x: f64, y: f64 },
    /// The end of a rendered frame: `MouseHandler.handleAccumulatedMovement` and the screen's
    /// render pass (a screen's hovered slot and drags only change here). A tape has one at every
    /// `FrameStart` record (for the frame before it).
    Frame,
    /// `MouseHandler.onScroll` raw offsets.
    Scroll { dx: f64, dy: f64 },
    /// `MouseHandler.turnPlayer` with the accumulated raw movement of one frame.
    Turn { dx: f64, dy: f64, smooth_camera: bool, scoping: bool },
    /// Window focus change.
    Focus { focused: bool },
    /// The chat screen submitted a chat message / a command (without the slash).
    Chat(String),
    Command(String),
    /// A command sent without a chat screen (clicked text, dialogs): `sendUnattendedCommand`.
    UnattendedCommand(String),
    /// A GUI-level action recorded by name with its arguments (tape `Gui::Action`), e.g. a slot
    /// click `handleInventoryMouseClick(containerId, slot, button, clickType)`.
    Gui { name: String, ints: Vec<i64>, strs: Vec<String> },
    /// The screen changed (tape `Gui::Screen`): class name, container id, title.
    Screen { class: String, container: i32, title: String },
}
