//! The keyboard/mouse model: `KeyMapping`, `ToggleKeyMapping` and the parts of `Options`,
//! `KeyboardHandler`, `MouseHandler` and `Gui.setScreen` that change key state.
//!
//! Java: `net.minecraft.client.{KeyMapping, ToggleKeyMapping, Options, ScrollWheelHandler}`.

use std::collections::BTreeSet;

/// `InputConstants.Type`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyType {
    Keysym,
    Scancode,
    Mouse,
}

/// Every `KeyMapping` of `Options` (26.2 `Options.java`), in declaration order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Key {
    Forward,
    Left,
    Back,
    Right,
    Jump,
    Sneak,
    Sprint,
    Inventory,
    SwapOffhand,
    Drop,
    Use,
    Attack,
    PickItem,
    Chat,
    PlayerList,
    Command,
    Friends,
    SocialInteractions,
    Screenshot,
    TogglePerspective,
    SmoothCamera,
    Fullscreen,
    Advancements,
    QuickActions,
    ToggleGui,
    ToggleSpectatorShaderEffects,
    Hotbar1,
    Hotbar2,
    Hotbar3,
    Hotbar4,
    Hotbar5,
    Hotbar6,
    Hotbar7,
    Hotbar8,
    Hotbar9,
    SaveToolbarActivator,
    LoadToolbarActivator,
    SpectatorOutlines,
    SpectatorHotbar,
}

pub const KEY_COUNT: usize = Key::SpectatorHotbar as usize + 1;

/// `(mapping name, default key type, default key value, toggle?, shouldRestore)`.
/// Key values are GLFW key codes / mouse buttons (26.1.2, 26.2); `-1` is `InputConstants.UNKNOWN`.
const DEFS: [(&str, KeyType, i32, bool, bool); KEY_COUNT] = [
    ("key.forward", KeyType::Keysym, 87, false, false),
    ("key.left", KeyType::Keysym, 65, false, false),
    ("key.back", KeyType::Keysym, 83, false, false),
    ("key.right", KeyType::Keysym, 68, false, false),
    ("key.jump", KeyType::Keysym, 32, false, false),
    ("key.sneak", KeyType::Keysym, 340, true, true),
    ("key.sprint", KeyType::Keysym, 341, true, true),
    ("key.inventory", KeyType::Keysym, 69, false, false),
    ("key.swapOffhand", KeyType::Keysym, 70, false, false),
    ("key.drop", KeyType::Keysym, 81, false, false),
    ("key.use", KeyType::Mouse, 1, true, false),
    ("key.attack", KeyType::Mouse, 0, true, true),
    ("key.pickItem", KeyType::Mouse, 2, false, false),
    ("key.chat", KeyType::Keysym, 84, false, false),
    ("key.playerlist", KeyType::Keysym, 258, false, false),
    ("key.command", KeyType::Keysym, 47, false, false),
    ("key.friends", KeyType::Keysym, 79, false, false),
    ("key.socialInteractions", KeyType::Keysym, 80, false, false),
    ("key.screenshot", KeyType::Keysym, 291, false, false),
    ("key.togglePerspective", KeyType::Keysym, 294, false, false),
    ("key.smoothCamera", KeyType::Keysym, -1, false, false),
    ("key.fullscreen", KeyType::Keysym, 300, false, false),
    ("key.advancements", KeyType::Keysym, 76, false, false),
    ("key.quickActions", KeyType::Keysym, 71, false, false),
    ("key.toggleGui", KeyType::Keysym, 290, false, false),
    ("key.toggleSpectatorShaderEffects", KeyType::Keysym, 293, false, false),
    ("key.hotbar.1", KeyType::Keysym, 49, false, false),
    ("key.hotbar.2", KeyType::Keysym, 50, false, false),
    ("key.hotbar.3", KeyType::Keysym, 51, false, false),
    ("key.hotbar.4", KeyType::Keysym, 52, false, false),
    ("key.hotbar.5", KeyType::Keysym, 53, false, false),
    ("key.hotbar.6", KeyType::Keysym, 54, false, false),
    ("key.hotbar.7", KeyType::Keysym, 55, false, false),
    ("key.hotbar.8", KeyType::Keysym, 56, false, false),
    ("key.hotbar.9", KeyType::Keysym, 57, false, false),
    ("key.saveToolbarActivator", KeyType::Keysym, 67, false, false),
    ("key.loadToolbarActivator", KeyType::Keysym, 88, false, false),
    ("key.spectatorOutlines", KeyType::Keysym, -1, false, false),
    ("key.spectatorHotbar", KeyType::Mouse, 2, false, false),
];

impl Key {
    pub fn from_index(i: usize) -> Key {
        assert!(i < KEY_COUNT);
        // SAFETY: repr(u8) with contiguous discriminants 0..KEY_COUNT.
        unsafe { std::mem::transmute(i as u8) }
    }
    /// `KeyMapping.getName()`
    pub fn name(self) -> &'static str {
        DEFS[self as usize].0
    }
    pub fn from_name(name: &str) -> Option<Key> {
        DEFS.iter().position(|d| d.0 == name).map(Key::from_index)
    }
    /// `options.keyHotbarSlots[i]`
    pub fn hotbar(i: usize) -> Key {
        Key::from_index(Key::Hotbar1 as usize + i)
    }
}

/// The option toggles `ToggleKeyMapping.needsToggle` reads.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ToggleOptions {
    pub toggle_crouch: bool,
    pub toggle_sprint: bool,
    pub toggle_attack: bool,
    pub toggle_use: bool,
}

#[derive(Clone, Copy, Debug)]
struct Mapping {
    key_type: KeyType,
    key_value: i32,
    is_down: bool,
    click_count: i32,
    /// `ToggleKeyMapping.releasedByScreenWhenDown`
    released_by_screen_when_down: bool,
}

/// All key mappings plus what the platform layer reports as physically held.
#[derive(Clone, Debug)]
pub struct Keys {
    m: [Mapping; KEY_COUNT],
    pub toggles: ToggleOptions,
    /// Keys `InputConstants.isKeyDown(window, key)` reports as held (GLFW's own state).
    /// Input injected at the handler level (the lab driver, golem's own controller) never
    /// reaches it, so this stays empty unless a driver with a real keyboard fills it.
    pub physical: BTreeSet<i32>,
}

impl Default for Keys {
    fn default() -> Self {
        let m = std::array::from_fn(|i| Mapping { key_type: DEFS[i].1, key_value: DEFS[i].2, is_down: false, click_count: 0, released_by_screen_when_down: false });
        Keys { m, toggles: ToggleOptions::default(), physical: BTreeSet::new() }
    }
}

impl Keys {
    /// `KeyMapping.setKey` from an `options.txt` / tape `bind.<name>` value such as
    /// `key.keyboard.w`, `key.mouse.left`, `key.keyboard.unknown`. Only the key *type* and
    /// whether it is bound matter to gameplay (`shouldSetOnIngameFocus`); the events golem is fed
    /// already name the mappings they act on.
    pub fn set_binding(&mut self, mapping: &str, key_name: &str) {
        let Some(k) = Key::from_name(mapping) else { return };
        let m = &mut self.m[k as usize];
        if key_name == "key.keyboard.unknown" {
            m.key_type = KeyType::Keysym;
            m.key_value = -1;
        } else if key_name.starts_with("key.mouse.") {
            m.key_type = KeyType::Mouse;
            m.key_value = match &key_name[10..] {
                "left" => 0,
                "right" => 1,
                "middle" => 2,
                o => o.parse().unwrap_or(3),
            };
        } else if key_name.starts_with("scancode.") {
            m.key_type = KeyType::Scancode;
            m.key_value = key_name[9..].parse().unwrap_or(0);
        } else {
            m.key_type = KeyType::Keysym;
            if m.key_value == -1 || DEFS[k as usize].1 != KeyType::Keysym {
                m.key_value = 0; // bound to some keyboard key
            }
        }
    }

    /// `ToggleKeyMapping.needsToggle`
    fn needs_toggle(&self, k: Key) -> bool {
        match k {
            Key::Sneak => self.toggles.toggle_crouch,
            Key::Sprint => self.toggles.toggle_sprint,
            Key::Attack => self.toggles.toggle_attack,
            Key::Use => self.toggles.toggle_use,
            _ => false,
        }
    }
    fn is_toggle(k: Key) -> bool {
        DEFS[k as usize].3
    }

    /// `KeyMapping.isDown()`
    #[inline]
    pub fn is_down(&self, k: Key) -> bool {
        self.m[k as usize].is_down
    }

    /// `KeyMapping.consumeClick()`
    pub fn consume_click(&mut self, k: Key) -> bool {
        let m = &mut self.m[k as usize];
        if m.click_count == 0 {
            return false;
        }
        m.click_count -= 1;
        true
    }

    /// `KeyMapping.setDown` / `ToggleKeyMapping.setDown`
    pub fn set_down(&mut self, k: Key, down: bool) {
        if Self::is_toggle(k) && self.needs_toggle(k) {
            if down {
                let m = &mut self.m[k as usize];
                m.is_down = !m.is_down;
            }
        } else {
            self.m[k as usize].is_down = down;
        }
    }

    /// `KeyMapping.set(key, state)` for the mappings bound to one physical key.
    pub fn set(&mut self, mappings: &[String], state: bool) {
        for name in mappings {
            if let Some(k) = Key::from_name(name) {
                self.set_down(k, state);
            }
        }
    }

    /// `KeyMapping.click(key)`
    pub fn click(&mut self, mappings: &[String]) {
        for name in mappings {
            if let Some(k) = Key::from_name(name) {
                self.m[k as usize].click_count += 1;
            }
        }
    }

    /// `KeyMapping.release()` / `ToggleKeyMapping.release()`
    fn release(&mut self, k: Key) {
        if Self::is_toggle(k) {
            let needs = self.needs_toggle(k);
            let m = &mut self.m[k as usize];
            if needs && m.is_down || m.released_by_screen_when_down {
                m.released_by_screen_when_down = true;
            }
            // ToggleKeyMapping.reset(): super.setDown(false); clickCount is left alone.
            m.is_down = false;
        } else {
            let m = &mut self.m[k as usize];
            m.click_count = 0;
            m.is_down = false;
        }
    }

    /// `KeyMapping.releaseAll()`
    pub fn release_all(&mut self) {
        for i in 0..KEY_COUNT {
            self.release(Key::from_index(i));
        }
    }

    /// `KeyMapping.setAll()`: on mouse grab every keyboard-bound mapping takes the platform's
    /// current key state.
    pub fn set_all(&mut self) {
        for i in 0..KEY_COUNT {
            let k = Key::from_index(i);
            let m = self.m[i];
            // shouldSetOnIngameFocus()
            let mut should = m.key_type == KeyType::Keysym && m.key_value != -1;
            if Self::is_toggle(k) {
                should = should && !self.needs_toggle(k);
            }
            if should {
                let down = self.physical.contains(&m.key_value);
                self.set_down(k, down);
            }
        }
    }

    /// `KeyMapping.restoreToggleStatesOnScreenClosed()`
    pub fn restore_toggle_states_on_screen_closed(&mut self) {
        for i in 0..KEY_COUNT {
            let k = Key::from_index(i);
            if !Self::is_toggle(k) {
                continue;
            }
            // shouldRestoreStateOnScreenClosed()
            let needs = self.needs_toggle(k);
            let m = &mut self.m[i];
            let should_restore = DEFS[i].4 && needs && m.key_type == KeyType::Keysym && m.released_by_screen_when_down;
            m.released_by_screen_when_down = false;
            if should_restore {
                // toggleKeyMapping.setDown(true) with needsToggle: flips
                m.is_down = !m.is_down;
            }
        }
    }

    /// `KeyMapping.resetToggleKeys()` (`LocalPlayer.respawn`)
    pub fn reset_toggle_keys(&mut self) {
        for i in 0..KEY_COUNT {
            if Self::is_toggle(Key::from_index(i)) {
                self.m[i].is_down = false;
            }
        }
    }

    /// `Minecraft.hasControlDown()`: the platform's key state, not a mapping.
    pub fn has_control_down(&self) -> bool {
        self.physical.contains(&341) || self.physical.contains(&345)
    }
}

/// `ScrollWheelHandler`
#[derive(Clone, Copy, Debug, Default)]
pub struct ScrollWheelHandler {
    accumulated_scroll_x: f64,
    accumulated_scroll_y: f64,
}

/// `Math.signum(double)`
fn signum(d: f64) -> f64 {
    if d == 0.0 || d.is_nan() {
        d
    } else if d > 0.0 {
        1.0
    } else {
        -1.0
    }
}

impl ScrollWheelHandler {
    /// `onMouseScroll`: returns `(wheelX, wheelY)`.
    pub fn on_mouse_scroll(&mut self, scaled_x: f64, scaled_y: f64) -> (i32, i32) {
        if self.accumulated_scroll_x != 0.0 && signum(scaled_x) != signum(self.accumulated_scroll_x) {
            self.accumulated_scroll_x = 0.0;
        }
        if self.accumulated_scroll_y != 0.0 && signum(scaled_y) != signum(self.accumulated_scroll_y) {
            self.accumulated_scroll_y = 0.0;
        }
        self.accumulated_scroll_x += scaled_x;
        self.accumulated_scroll_y += scaled_y;
        let wheel_x = self.accumulated_scroll_x as i32;
        let wheel_y = self.accumulated_scroll_y as i32;
        if wheel_x == 0 && wheel_y == 0 {
            return (0, 0);
        }
        self.accumulated_scroll_x -= wheel_x as f64;
        self.accumulated_scroll_y -= wheel_y as f64;
        (wheel_x, wheel_y)
    }

    /// `getNextScrollWheelSelection`
    pub fn get_next_scroll_wheel_selection(wheel: f64, mut current_selected: i32, limit: i32) -> i32 {
        let step = signum(wheel) as i32;
        current_selected -= step;
        current_selected = current_selected.max(-1);
        while current_selected < 0 {
            current_selected += limit;
        }
        while current_selected >= limit {
            current_selected -= limit;
        }
        current_selected
    }
}

pub const SIGNUM: fn(f64) -> f64 = signum;
