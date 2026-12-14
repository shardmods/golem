//! Player input: the key-level model `KeyboardInput.tick` reads, the `Input` record sent
//! in `ServerboundPlayerInputPacket`, and mouse turning (`MouseHandler.turnPlayer`).

use golem_math::Vec2;

/// `net.minecraft.world.entity.player.Input`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub struct Input {
    pub forward: bool,
    pub backward: bool,
    pub left: bool,
    pub right: bool,
    pub jump: bool,
    pub shift: bool,
    pub sprint: bool,
}

impl Input {
    pub const EMPTY: Input =
        Input { forward: false, backward: false, left: false, right: false, jump: false, shift: false, sprint: false };

    /// `Input.STREAM_CODEC` flags byte.
    pub fn to_flags(self) -> u8 {
        (self.forward as u8)
            | (self.backward as u8) << 1
            | (self.left as u8) << 2
            | (self.right as u8) << 3
            | (self.jump as u8) << 4
            | (self.shift as u8) << 5
            | (self.sprint as u8) << 6
    }

    pub fn from_flags(flags: u8) -> Input {
        Input {
            forward: flags & 1 != 0,
            backward: flags & 2 != 0,
            left: flags & 4 != 0,
            right: flags & 8 != 0,
            jump: flags & 16 != 0,
            shift: flags & 32 != 0,
            sprint: flags & 64 != 0,
        }
    }
}

/// `ClientInput` / `KeyboardInput`
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct ClientInput {
    /// `keyPresses`
    pub key_presses: Input,
    /// `moveVector` (x = left impulse, y = forward impulse)
    pub move_vector: Vec2,
}

impl ClientInput {
    /// `KeyboardInput.calculateImpulse`
    #[inline]
    fn calculate_impulse(positive: bool, negative: bool) -> f32 {
        if positive == negative {
            0.0
        } else if positive {
            1.0
        } else {
            -1.0
        }
    }

    /// `KeyboardInput.tick()` with `keys` = the current `KeyMapping.isDown()` values
    /// (`keyUp, keyDown, keyLeft, keyRight, keyJump, keyShift, keySprint`).
    pub fn tick(&mut self, keys: Input) {
        self.key_presses = keys;
        let forward_impulse = Self::calculate_impulse(keys.forward, keys.backward);
        let left_impulse = Self::calculate_impulse(keys.left, keys.right);
        self.move_vector = Vec2::new(left_impulse, forward_impulse).normalized();
    }

    /// `ClientInput.hasForwardImpulse()`
    #[inline]
    pub fn has_forward_impulse(&self) -> bool {
        self.move_vector.y > 1.0E-5f32
    }

    /// `ClientInput.makeJump()`
    #[inline]
    pub fn make_jump(&mut self) {
        self.key_presses.jump = true;
    }
}

/// `MouseHandler.turnPlayer` for the non-smooth, non-scoping case: converts accumulated raw
/// mouse deltas into the `(xo, yo)` passed to `Entity.turn`.
///
/// `sensitivity` is `options.sensitivity().get()` (0.0..=1.0, default 0.5).
#[inline]
pub fn mouse_turn_deltas(sensitivity: f64, accumulated_dx: f64, accumulated_dy: f64) -> (f64, f64) {
    // double ss = sensitivity * 0.6F + 0.2F;   (float constants promoted to double)
    let ss = sensitivity * (0.6f32 as f64) + (0.2f32 as f64);
    let sensitivity_mod = ss * ss * ss;
    let sens = sensitivity_mod * 8.0;
    (accumulated_dx * sens, accumulated_dy * sens)
}

/// Same for a spyglass-scoping first-person player (`sensitivityMod` instead of `sens`).
#[inline]
pub fn mouse_turn_deltas_scoping(sensitivity: f64, accumulated_dx: f64, accumulated_dy: f64) -> (f64, f64) {
    let ss = sensitivity * (0.6f32 as f64) + (0.2f32 as f64);
    let sensitivity_mod = ss * ss * ss;
    (accumulated_dx * sensitivity_mod, accumulated_dy * sensitivity_mod)
}
