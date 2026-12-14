//! The parts of `MouseHandler` a screen sees: the cursor position (`onMove`, re-centred by
//! `grabMouse`/`releaseMouse`), the button held for drags (`activeButton`), the double-click rule
//! (`lastClick`, 250 ms, same screen, same button) and the per-frame accumulated movement that
//! `handleAccumulatedMovement` turns into `mouseMoved`/`mouseDragged`.

/// `MouseHandler` state for screens.
#[derive(Clone, Debug)]
pub struct Mouse {
    /// `xpos`, `ypos`: window coordinates.
    pub xpos: f64,
    pub ypos: f64,
    ignore_first_move: bool,
    accumulated_dx: f64,
    accumulated_dy: f64,
    /// `activeButton` (button, modifiers) while a button is held.
    pub active_button: Option<(i32, u32)>,
    /// `lastClick`: `Util.getMillis()` and the screen (its serial) of the last accepted press.
    last_click: Option<(i64, u64)>,
    last_click_button: i32,
    /// `mouseGrabbed` as last seen (grabbing and releasing re-centre the cursor).
    last_grabbed: bool,
}

impl Default for Mouse {
    fn default() -> Self {
        Mouse { xpos: 0.0, ypos: 0.0, ignore_first_move: true, accumulated_dx: 0.0, accumulated_dy: 0.0, active_button: None, last_click: None, last_click_button: 0, last_grabbed: false }
    }
}

impl Mouse {
    /// Follow `grabMouse` / `releaseMouse` (crate::interact owns the grab state): both put the
    /// cursor at the window centre; grabbing also sets `ignoreFirstMove`.
    pub(crate) fn sync_grab(&mut self, grabbed: bool, w: &super::Window) {
        if grabbed != self.last_grabbed {
            self.last_grabbed = grabbed;
            self.xpos = (w.screen_width / 2) as f64;
            self.ypos = (w.screen_height / 2) as f64;
            if grabbed {
                self.ignore_first_move = true;
            }
        }
    }

    /// `onMove(xpos, ypos)`
    pub(crate) fn on_move(&mut self, x: f64, y: f64, window_active: bool) {
        if self.ignore_first_move {
            self.xpos = x;
            self.ypos = y;
            self.ignore_first_move = false;
        } else {
            if window_active {
                self.accumulated_dx += x - self.xpos;
                self.accumulated_dy += y - self.ypos;
            }
            self.xpos = x;
            self.ypos = y;
        }
    }

    /// The button part of `onButton`: `activeButton`.
    pub(crate) fn on_button(&mut self, button: i32, mods: u32, pressed: bool) {
        if pressed {
            self.active_button = Some((button, mods));
        } else {
            self.active_button = None;
        }
    }

    /// `currentTime - lastClick.time() < 250 && lastClick.screen() == screen && lastClickButton == button`
    pub(crate) fn is_double_click(&self, now_ms: i64, screen: u64, button: i32) -> bool {
        matches!(self.last_click, Some((t, s)) if now_ms - t < 250 && s == screen) && self.last_click_button == button
    }
    /// `screen.mouseClicked` returned true.
    pub(crate) fn clicked(&mut self, now_ms: i64, screen: u64, button: i32) {
        self.last_click = Some((now_ms, screen));
        self.last_click_button = button;
    }

    /// `handleAccumulatedMovement`: was there movement this frame? Resets the accumulators.
    pub(crate) fn take_moved(&mut self) -> bool {
        let moved = self.accumulated_dx != 0.0 || self.accumulated_dy != 0.0;
        self.accumulated_dx = 0.0;
        self.accumulated_dy = 0.0;
        moved
    }

    /// `getScaledXPos/YPos`: GUI coordinates of the cursor.
    pub fn scaled(&self, w: &super::Window) -> (f64, f64) {
        scaled(self.xpos, self.ypos, w)
    }
}

/// `x * guiScaledWidth / screenWidth`, `y * guiScaledHeight / screenHeight`.
pub fn scaled(x: f64, y: f64, w: &super::Window) -> (f64, f64) {
    (x * w.gui_width as f64 / w.screen_width as f64, y * w.gui_height as f64 / w.screen_height as f64)
}
