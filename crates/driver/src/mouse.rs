//! Mouse movement as a hand produces it.
//!
//! A mouse reports whole counts. `MouseHandler.turnPlayer` turns the sum of one frame's counts
//! into degrees: `counts * (s*0.6+0.2)^3 * 8 * 0.15` with `s = options.sensitivity`. So every
//! rotation a real player ever has is the spawn rotation plus a whole number of counts times that
//! constant, accumulated in `f32` frame by frame. The driver never writes a rotation: it only
//! plans count sequences, and the client applies them through the same `turn` path as a tape's
//! `Turn` records.

use crate::timing::Rng;

/// Degrees of rotation per mouse count at a sensitivity (`MouseHandler.turnPlayer` then
/// `Entity.turn`).
pub fn degrees_per_count(sensitivity: f64) -> f64 {
    let ss = sensitivity * 0.6 + 0.2;
    ss * ss * ss * 8.0 * 0.15
}

/// Whole counts that bring the view from (`yaw`, `pitch`) as close as a mouse can get to
/// (`to_yaw`, `to_pitch`), turning the short way round. Pitch is limited to what
/// `Entity.turn` allows (±90).
pub fn counts_to(yaw: f32, pitch: f32, to_yaw: f32, to_pitch: f32, sensitivity: f64, invert_x: bool, invert_y: bool) -> (i64, i64) {
    let dpc = degrees_per_count(sensitivity);
    let mut dyaw = (to_yaw as f64 - yaw as f64) % 360.0;
    if dyaw >= 180.0 {
        dyaw -= 360.0;
    }
    if dyaw < -180.0 {
        dyaw += 360.0;
    }
    let dpitch = to_pitch.clamp(-90.0, 90.0) as f64 - pitch as f64;
    let cx = (dyaw / dpc).round() as i64;
    let cy = (dpitch / dpc).round() as i64;
    (if invert_x { -cx } else { cx }, if invert_y { -cy } else { cy })
}

/// One planned hand movement: `total` counts spread over `duration_ns` along a minimum-jerk
/// profile (the bell-shaped speed curve of a point-to-point reach), with a slight sideways bow.
/// `step` returns what the mouse reported during one frame.
#[derive(Clone, Debug)]
pub struct MousePlan {
    total: (i64, i64),
    emitted: (i64, i64),
    duration_ns: u64,
    elapsed_ns: u64,
    /// Sideways bow as a fraction of the distance (signed).
    bow: f64,
}

impl MousePlan {
    /// Plan a movement of (`dx`, `dy`) counts. Duration follows Fitts' law with the bot's own
    /// noise: about 120 ms for a nudge, 300–450 ms for a half turn at default sensitivity.
    pub fn new(dx: i64, dy: i64, rng: &mut Rng) -> MousePlan {
        let dist = ((dx * dx + dy * dy) as f64).sqrt();
        let secs = (0.09 + 0.085 * (1.0 + dist / 30.0).log2()) * rng.range(0.85, 1.2);
        let bow = if dist > 40.0 { rng.normal() * 0.03 } else { 0.0 };
        MousePlan { total: (dx, dy), emitted: (0, 0), duration_ns: (secs * 1e9) as u64, elapsed_ns: 0, bow }
    }
    /// The same movement over an explicit duration.
    pub fn with_duration(dx: i64, dy: i64, duration_ns: u64) -> MousePlan {
        MousePlan { total: (dx, dy), emitted: (0, 0), duration_ns, elapsed_ns: 0, bow: 0.0 }
    }
    pub fn total(&self) -> (i64, i64) {
        self.total
    }
    pub fn is_done(&self) -> bool {
        self.emitted == self.total
    }
    /// Counts reported during a frame that lasted `frame_ns`.
    pub fn step(&mut self, frame_ns: u64) -> (i64, i64) {
        self.elapsed_ns += frame_ns;
        let (tx, ty) = (self.total.0 as f64, self.total.1 as f64);
        let want = if self.elapsed_ns >= self.duration_ns {
            self.total
        } else {
            let tau = self.elapsed_ns as f64 / self.duration_ns as f64;
            let s = tau * tau * tau * (10.0 - 15.0 * tau + 6.0 * tau * tau);
            // Bow: perpendicular offset, zero at both ends.
            let b = self.bow * (std::f64::consts::PI * tau).sin();
            (((tx * s - ty * b).round()) as i64, ((ty * s + tx * b).round()) as i64)
        };
        let d = (want.0 - self.emitted.0, want.1 - self.emitted.1);
        self.emitted = want;
        d
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_sensitivity_is_0_15_degrees_per_count() {
        assert!((degrees_per_count(0.5) - 0.15).abs() < 1e-12);
    }

    #[test]
    fn plan_emits_exactly_its_total_in_whole_counts() {
        let mut rng = Rng::new(3);
        for (dx, dy) in [(600, -40), (-1, 0), (0, 0), (37, 911), (-1200, 300)] {
            let mut p = MousePlan::new(dx, dy, &mut rng);
            let mut sum = (0, 0);
            let mut frames = 0;
            while !p.is_done() {
                let d = p.step(6_944_444);
                sum.0 += d.0;
                sum.1 += d.1;
                frames += 1;
                assert!(frames < 2000);
            }
            assert_eq!(sum, (dx, dy));
        }
    }

    #[test]
    fn turns_take_the_short_way() {
        let (cx, cy) = counts_to(170.0, 0.0, -170.0, 0.0, 0.5, false, false);
        assert_eq!((cx, cy), (133, 0)); // 20 degrees / 0.15
        let (cx, _) = counts_to(-170.0, 0.0, 170.0, 0.0, 0.5, false, false);
        assert_eq!(cx, -133);
        let (_, cy) = counts_to(0.0, 80.0, 0.0, 200.0, 0.5, false, true);
        assert_eq!(cy, -67); // clamped to 90, inverted
    }
}
