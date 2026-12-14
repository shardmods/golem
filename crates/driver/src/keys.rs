//! Default key bindings: which physical key or button a mapping sits on, and what the event for
//! it looks like on each version's platform layer (GLFW up to 26.2, SDL in 26.3). See
//! `recorder/TAPE.md`, "Input". Checked against the `bind.*` entries and key events on the tapes.

use golem_client::input::InputEvent;
use golem_proto::Version;

struct Bind {
    /// The mapping asked for, then the other mappings bound to the same physical key by default
    /// (a key event carries all of them, in `KeyMapping` registration order).
    mappings: &'static [&'static str],
    glfw: i32,
    sdl_scancode: i32,
    /// Modifier bits the key's own press carries (GLFW, SDL).
    mods: (u32, u32),
}

const fn k(mappings: &'static [&'static str], glfw: i32, sdl: i32) -> Bind {
    Bind { mappings, glfw, sdl_scancode: sdl, mods: (0, 0) }
}

const KEYS: &[Bind] = &[
    k(&["key.forward"], 87, 26),
    k(&["key.left", "key.debug.reloadChunk"], 65, 4),
    k(&["key.back", "key.debug.dumpDynamicTextures"], 83, 22),
    k(&["key.right", "key.debug.clearChat"], 68, 7),
    k(&["key.jump"], 32, 44),
    Bind { mappings: &["key.sneak"], glfw: 340, sdl_scancode: 225, mods: (1, 1) },
    Bind { mappings: &["key.sprint"], glfw: 341, sdl_scancode: 224, mods: (2, 0x40) },
    k(&["key.drop"], 81, 20),
    k(&["key.inventory"], 69, 8),
    k(&["key.chat", "key.debug.reloadResourcePacks"], 84, 23),
    k(&["key.command"], 47, 56),
    k(&["key.swapOffhand"], 70, 9),
    k(&["key.playerlist"], 258, 43),
    k(&["key.hotbar.1", "key.debug.profilingChart"], 49, 30),
    k(&["key.hotbar.2", "key.debug.fpsCharts"], 50, 31),
    k(&["key.hotbar.3", "key.debug.networkCharts"], 51, 32),
    k(&["key.hotbar.4", "key.debug.lightmapTexture"], 52, 33),
    k(&["key.hotbar.5"], 53, 34),
    k(&["key.hotbar.6"], 54, 35),
    k(&["key.hotbar.7"], 55, 36),
    k(&["key.hotbar.8"], 56, 37),
    k(&["key.hotbar.9"], 57, 38),
    k(&["key.escape"], 256, 41),
];

/// (mappings, GLFW button, SDL button)
const BUTTONS: &[(&[&str], u32, u32)] = &[(&["key.attack"], 0, 1), (&["key.use"], 1, 3), (&["key.pickItem", "key.spectatorHotbar"], 2, 2)];

/// A mouse button (0 left, 1 right, 2 middle) at a cursor position in window coordinates, with
/// modifier bits (shift: 1 on both platforms).
pub fn button_event(v: Version, button: usize, down: bool, mods: u32, x: f64, y: f64) -> InputEvent {
    let sdl = v >= Version::V26_3;
    let (maps, glfw, sdl_b) = BUTTONS[button.min(2)];
    InputEvent::MouseButton { action: down as u8, button: if sdl { sdl_b } else { glfw }, mods, x, y, mappings: maps.iter().map(|s| s.to_string()).collect() }
}

/// Every mapping `key_event` knows.
pub fn known_mappings() -> impl Iterator<Item = &'static str> {
    KEYS.iter().map(|b| b.mappings[0]).chain(BUTTONS.iter().map(|b| b.0[0]))
}

/// The input event a default-bound client gets when the key (or mouse button) of `mapping` goes
/// down or up. An unknown mapping yields a key event carrying only that mapping name (enough for
/// gameplay, which acts on mapping names).
pub fn key_event(v: Version, mapping: &str, down: bool) -> InputEvent {
    let sdl = v >= Version::V26_3;
    let action = down as u8;
    if let Some((maps, glfw, sdl_b)) = BUTTONS.iter().find(|b| b.0[0] == mapping) {
        return InputEvent::MouseButton { action, button: if sdl { *sdl_b } else { *glfw }, mods: 0, x: 0.0, y: 0.0, mappings: maps.iter().map(|s| s.to_string()).collect() };
    }
    match KEYS.iter().find(|b| b.mappings[0] == mapping) {
        Some(b) => InputEvent::Key {
            action,
            key: if sdl { b.sdl_scancode } else { b.glfw },
            mods: if down { if sdl { b.mods.1 } else { b.mods.0 } } else { 0 },
            mappings: b.mappings.iter().map(|s| s.to_string()).collect(),
        },
        None => InputEvent::Key { action, key: -1, mods: 0, mappings: vec![mapping.to_owned()] },
    }
}
