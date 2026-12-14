//! `java.lang.Math` semantics that differ from Rust's std.

/// `Math.min(double, double)`: NaN-propagating, `-0.0 < +0.0`.
#[inline(always)]
pub fn min(a: f64, b: f64) -> f64 {
    if a != a {
        return a;
    }
    if a == 0.0 && b == 0.0 && b.to_bits() == (-0.0f64).to_bits() {
        return b;
    }
    if a <= b {
        a
    } else {
        b
    }
}

/// `Math.max(double, double)`: NaN-propagating, `+0.0 > -0.0`.
#[inline(always)]
pub fn max(a: f64, b: f64) -> f64 {
    if a != a {
        return a;
    }
    if a == 0.0 && b == 0.0 && a.to_bits() == (-0.0f64).to_bits() {
        return b;
    }
    if a >= b {
        a
    } else {
        b
    }
}

/// `Math.min(float, float)`.
#[inline(always)]
pub fn minf(a: f32, b: f32) -> f32 {
    if a != a {
        return a;
    }
    if a == 0.0 && b == 0.0 && b.to_bits() == (-0.0f32).to_bits() {
        return b;
    }
    if a <= b {
        a
    } else {
        b
    }
}

/// `Math.max(float, float)`.
#[inline(always)]
pub fn maxf(a: f32, b: f32) -> f32 {
    if a != a {
        return a;
    }
    if a == 0.0 && b == 0.0 && a.to_bits() == (-0.0f32).to_bits() {
        return b;
    }
    if a >= b {
        a
    } else {
        b
    }
}

/// `Math.round(double)`: `floor(x + 1/2)` computed exactly, saturating to long.
#[inline]
pub fn round(x: f64) -> i64 {
    if x != x {
        return 0;
    }
    let f = x.floor();
    // x - floor(x) is exact for finite doubles.
    let r = if x - f >= 0.5 { f + 1.0 } else { f };
    r as i64
}

/// `Math.signum(double)`.
#[inline]
pub fn signum(x: f64) -> f64 {
    if x == 0.0 || x != x {
        x
    } else if x > 0.0 {
        1.0
    } else {
        -1.0
    }
}

/// `Math.floorMod(int, int)`.
#[inline]
pub fn floor_mod(a: i32, b: i32) -> i32 {
    let m = a.wrapping_rem(b);
    if m != 0 && ((m ^ b) < 0) {
        m + b
    } else {
        m
    }
}

/// `Math.floorDiv(int, int)`.
#[inline]
pub fn floor_div(a: i32, b: i32) -> i32 {
    let q = a.wrapping_div(b);
    if (a % b != 0) && ((a < 0) != (b < 0)) {
        q - 1
    } else {
        q
    }
}

/// `Double.compare(a, b) == 0` (bitwise equality with NaNs canonicalised).
#[inline]
pub fn double_equals(a: f64, b: f64) -> bool {
    if a != a && b != b {
        return true;
    }
    a.to_bits() == b.to_bits()
}

/// `com.google.common.math.DoubleMath.fuzzyEquals`.
#[inline]
pub fn fuzzy_equals(a: f64, b: f64, tolerance: f64) -> bool {
    // Math.copySign(a - b, 1.0) <= tolerance || a == b || (isNaN(a) && isNaN(b))
    (a - b).abs() <= tolerance || a == b || (a != a && b != b)
}

/// `Math.acos(double)`: delegates to `StrictMath.acos` (fdlibm `e_acos.c`).
pub fn acos(x: f64) -> f64 {
    crate::fdlibm::acos(x)
}

/// Which `java.lang.Math` trigonometry the emulated client's JVM uses.
///
/// `Math.cos` is a HotSpot intrinsic whose result depends on the CPU architecture: real
/// clients on different platforms disagree in the last bit for a few percent of arguments.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum JvmMath {
    /// HotSpot on x86-64 (Windows / Linux / Intel macOS): the Intel LIBM stub,
    /// [`crate::hotspot_x86::cos`].
    #[default]
    HotspotX86_64,
    /// fdlibm (`StrictMath`): a JVM running `Math.cos` without the x86 intrinsic.
    Fdlibm,
}

/// `Math.cos(double)` for the given JVM flavour. Only elytra flight
/// (`LivingEntity.updateFallFlyingMovement`) uses it.
#[inline]
pub fn cos(jvm: JvmMath, x: f64) -> f64 {
    match jvm {
        JvmMath::HotspotX86_64 => crate::hotspot_x86::cos(x),
        JvmMath::Fdlibm => crate::fdlibm::cos(x),
    }
}
