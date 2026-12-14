//! Port of `net.minecraft.util.Mth`.
//!
//! Naming: Java overloads are suffixed with the operand type where needed
//! (`floor` = `floor(double)`, `floorf` = `floor(float)`, ...).

use crate::java;

pub const PI: f32 = std::f64::consts::PI as f32;
pub const HALF_PI: f32 = (std::f64::consts::PI / 2.0) as f32;
pub const TWO_PI: f32 = (std::f64::consts::PI * 2.0) as f32;
/// `(float)(Math.PI / 180.0)`
pub const DEG_TO_RAD: f32 = (std::f64::consts::PI / 180.0) as f32;
/// `180.0F / (float)Math.PI`
pub const RAD_TO_DEG: f32 = 180.0f32 / (std::f64::consts::PI as f32);
pub const EPSILON: f32 = 1.0E-5;

const SIN_SCALE: f64 = 10430.378350470453;

/// `Mth.SIN`, dumped from the JVM (`(float)Math.sin(i / 10430.378350470453)`).
static SIN: [f32; 65536] = {
    let bytes = include_bytes!("../data/sin.bin");
    let mut out = [0.0f32; 65536];
    let mut i = 0;
    while i < 65536 {
        out[i] = f32::from_bits(u32::from_le_bytes([
            bytes[i * 4],
            bytes[i * 4 + 1],
            bytes[i * 4 + 2],
            bytes[i * 4 + 3],
        ]));
        i += 1;
    }
    out
};

/// `Mth.ASIN_TAB` followed by `Mth.COS_TAB` (257 doubles each), dumped from the JVM.
static ATAN_TABS: [[f64; 257]; 2] = {
    let bytes = include_bytes!("../data/atan2_tabs.bin");
    let mut out = [[0.0f64; 257]; 2];
    let mut t = 0;
    while t < 2 {
        let mut i = 0;
        while i < 257 {
            let o = (t * 257 + i) * 8;
            out[t][i] = f64::from_bits(u64::from_le_bytes([
                bytes[o],
                bytes[o + 1],
                bytes[o + 2],
                bytes[o + 3],
                bytes[o + 4],
                bytes[o + 5],
                bytes[o + 6],
                bytes[o + 7],
            ]));
            i += 1;
        }
        t += 1;
    }
    out
};

/// Raw access to the sine table (for checksums in tests).
pub fn sin_table() -> &'static [f32; 65536] {
    &SIN
}

/// `Mth.sin(double)`. Java callers passing a `float` promote it to double first.
#[inline(always)]
pub fn sin(i: f64) -> f32 {
    SIN[(((i * SIN_SCALE) as i64) & 65535) as usize]
}

/// `Mth.cos(double)`.
#[inline(always)]
pub fn cos(i: f64) -> f32 {
    SIN[(((i * SIN_SCALE + 16384.0) as i64) & 65535) as usize]
}

/// `Mth.sin` called with a Java `float` argument.
#[inline(always)]
pub fn sinf(i: f32) -> f32 {
    sin(i as f64)
}

/// `Mth.cos` called with a Java `float` argument.
#[inline(always)]
pub fn cosf(i: f32) -> f32 {
    cos(i as f64)
}

/// `Mth.sqrt(float)`: `(float)Math.sqrt(x)`.
#[inline(always)]
pub fn sqrt(x: f32) -> f32 {
    (x as f64).sqrt() as f32
}

/// `Mth.floor(float)`.
#[inline(always)]
pub fn floorf(v: f32) -> i32 {
    (v as f64).floor() as i32
}

/// `Mth.floor(double)`.
#[inline(always)]
pub fn floor(v: f64) -> i32 {
    v.floor() as i32
}

/// `Mth.lfloor(double)`.
#[inline(always)]
pub fn lfloor(v: f64) -> i64 {
    v.floor() as i64
}

/// `Mth.ceil(float)`.
#[inline(always)]
pub fn ceilf(v: f32) -> i32 {
    (v as f64).ceil() as i32
}

/// `Mth.ceil(double)`.
#[inline(always)]
pub fn ceil(v: f64) -> i32 {
    v.ceil() as i32
}

/// `Mth.clamp(int, int, int)`.
#[inline(always)]
pub fn clampi(value: i32, min: i32, max: i32) -> i32 {
    value.max(min).min(max)
}

/// `Mth.clamp(float, float, float)`.
#[inline(always)]
pub fn clampf(value: f32, min: f32, max: f32) -> f32 {
    if value < min {
        min
    } else {
        java::minf(value, max)
    }
}

/// `Mth.clamp(double, double, double)`.
#[inline(always)]
pub fn clamp(value: f64, min: f64, max: f64) -> f64 {
    if value < min {
        min
    } else {
        java::min(value, max)
    }
}

/// `Mth.clampedLerp(double, double, double)`.
#[inline]
pub fn clamped_lerp(factor: f64, min: f64, max: f64) -> f64 {
    if factor < 0.0 {
        min
    } else if factor > 1.0 {
        max
    } else {
        lerp(factor, min, max)
    }
}

/// `Mth.clampedLerp(float, float, float)`.
#[inline]
pub fn clamped_lerpf(factor: f32, min: f32, max: f32) -> f32 {
    if factor < 0.0 {
        min
    } else if factor > 1.0 {
        max
    } else {
        lerpf(factor, min, max)
    }
}

/// `Mth.absMax(double, double)`.
#[inline]
pub fn abs_max(a: f64, b: f64) -> f64 {
    java::max(a.abs(), b.abs())
}

/// `Mth.equal(float, float)`.
#[inline(always)]
pub fn equalf(a: f32, b: f32) -> bool {
    (b - a).abs() < 1.0E-5f32
}

/// `Mth.equal(double, double)`: `Math.abs(b - a) < 1.0E-5F` (float constant promoted).
#[inline(always)]
pub fn equal(a: f64, b: f64) -> bool {
    (b - a).abs() < (1.0E-5f32 as f64)
}

/// `Mth.positiveModulo(float, float)`.
#[inline]
pub fn positive_modulof(input: f32, m: f32) -> f32 {
    (input % m + m) % m
}

/// `Mth.positiveModulo(double, double)`.
#[inline]
pub fn positive_modulo(input: f64, m: f64) -> f64 {
    (input % m + m) % m
}

/// `Mth.packDegrees(float)`.
#[inline]
pub fn pack_degrees(angle: f32) -> i8 {
    floorf(angle * 256.0 / 360.0) as i8
}

/// `Mth.unpackDegrees(byte)`: `rot * 360 / 256.0F` (int multiply, then float divide).
#[inline]
pub fn unpack_degrees(rot: i8) -> f32 {
    ((rot as i32) * 360) as f32 / 256.0
}

/// `Mth.wrapDegrees(int)`.
#[inline]
pub fn wrap_degreesi(angle: i32) -> i32 {
    let mut n = angle.wrapping_rem(360);
    if n >= 180 {
        n -= 360;
    }
    if n < -180 {
        n += 360;
    }
    n
}

/// `Mth.wrapDegrees(float)`.
#[inline]
pub fn wrap_degreesf(angle: f32) -> f32 {
    let mut n = angle % 360.0f32;
    if n >= 180.0 {
        n -= 360.0;
    }
    if n < -180.0 {
        n += 360.0;
    }
    n
}

/// `Mth.wrapDegrees(double)`.
#[inline]
pub fn wrap_degrees(angle: f64) -> f64 {
    let mut n = angle % 360.0;
    if n >= 180.0 {
        n -= 360.0;
    }
    if n < -180.0 {
        n += 360.0;
    }
    n
}

/// `Mth.wrapDegrees90(float)`.
#[inline]
pub fn wrap_degrees90(angle: f32) -> f32 {
    let mut n = angle % 90.0f32;
    if n >= 45.0 {
        n -= 90.0;
    }
    if n < -45.0 {
        n += 90.0;
    }
    n
}

/// `Mth.degreesDifference(float, float)`.
#[inline]
pub fn degrees_difference(from: f32, to: f32) -> f32 {
    wrap_degreesf(to - from)
}

/// `Mth.degreesDifferenceAbs(float, float)`.
#[inline]
pub fn degrees_difference_abs(a: f32, b: f32) -> f32 {
    degrees_difference(a, b).abs()
}

/// `Mth.rotateIfNecessary(float, float, float)`.
#[inline]
pub fn rotate_if_necessary(base: f32, target: f32, max_diff: f32) -> f32 {
    let delta = degrees_difference(base, target);
    let clamped = clampf(delta, -max_diff, max_diff);
    target - clamped
}

/// `Mth.approach(float, float, float)`.
#[inline]
pub fn approach(current: f32, target: f32, increment: f32) -> f32 {
    let increment = increment.abs();
    if current < target {
        clampf(current + increment, current, target)
    } else {
        clampf(current - increment, target, current)
    }
}

/// `Mth.approachDegrees(float, float, float)`.
#[inline]
pub fn approach_degrees(current: f32, target: f32, increment: f32) -> f32 {
    let difference = degrees_difference(current, target);
    approach(current, current + difference, increment)
}

/// `Mth.smallestEncompassingPowerOfTwo(int)`.
#[inline]
pub fn smallest_encompassing_power_of_two(input: i32) -> i32 {
    let mut r = input.wrapping_sub(1);
    r |= r >> 1;
    r |= r >> 2;
    r |= r >> 4;
    r |= r >> 8;
    r |= r >> 16;
    r.wrapping_add(1)
}

/// `Mth.isPowerOfTwo(int)`.
#[inline]
pub fn is_power_of_two(input: i32) -> bool {
    input != 0 && (input & input.wrapping_sub(1)) == 0
}

const MULTIPLY_DE_BRUIJN_BIT_POSITION: [i32; 32] = [
    0, 1, 28, 2, 29, 14, 24, 3, 30, 22, 20, 15, 25, 17, 4, 8, 31, 27, 13, 23, 21, 19, 16, 7, 26, 12, 18, 6, 11, 5, 10,
    9,
];

/// `Mth.ceillog2(int)`.
#[inline]
pub fn ceillog2(input: i32) -> i32 {
    let input = if is_power_of_two(input) { input } else { smallest_encompassing_power_of_two(input) };
    MULTIPLY_DE_BRUIJN_BIT_POSITION[((((input as i64).wrapping_mul(125613361i64) >> 27) as i32) & 31) as usize]
}

/// `Mth.log2(int)`.
#[inline]
pub fn log2(input: i32) -> i32 {
    ceillog2(input) - if is_power_of_two(input) { 0 } else { 1 }
}

/// `Mth.frac(float)`: `num - floor(num)` (int converted to float).
#[inline]
pub fn fracf(num: f32) -> f32 {
    num - floorf(num) as f32
}

/// `Mth.frac(double)`: `num - lfloor(num)` (long converted to double).
#[inline]
pub fn frac(num: f64) -> f64 {
    num - lfloor(num) as f64
}

/// `Mth.getSeed(int, int, int)`.
#[inline]
pub fn get_seed(x: i32, y: i32, z: i32) -> i64 {
    // long seed = x * 3129871 ^ z * 116129781L ^ y;  (x * 3129871 is an int multiply)
    let mut seed: i64 = (x.wrapping_mul(3129871) as i64) ^ (z as i64).wrapping_mul(116129781i64) ^ (y as i64);
    seed = seed.wrapping_mul(seed).wrapping_mul(42317861i64).wrapping_add(seed.wrapping_mul(11i64));
    seed >> 16
}

/// `Mth.inverseLerp(double, double, double)`.
#[inline]
pub fn inverse_lerp(value: f64, min: f64, max: f64) -> f64 {
    (value - min) / (max - min)
}

/// `Mth.inverseLerp(float, float, float)`.
#[inline]
pub fn inverse_lerpf(value: f32, min: f32, max: f32) -> f32 {
    (value - min) / (max - min)
}

/// `Mth.fastInvSqrt(double)`.
#[inline]
pub fn fast_inv_sqrt(x: f64) -> f64 {
    let xhalf = 0.5 * x;
    let mut i = x.to_bits() as i64;
    i = 6910469410427058090i64.wrapping_sub(i >> 1);
    let x = f64::from_bits(i as u64);
    x * (1.5 - xhalf * x * x)
}

/// `Mth.atan2(double, double)`.
pub fn atan2(mut y: f64, mut x: f64) -> f64 {
    let d2 = x * x + y * y;
    if d2 != d2 {
        return f64::NAN;
    }
    let neg_y = y < 0.0;
    if neg_y {
        y = -y;
    }
    let neg_x = x < 0.0;
    if neg_x {
        x = -x;
    }
    let steep = y > x;
    if steep {
        std::mem::swap(&mut x, &mut y);
    }
    let rinv = fast_inv_sqrt(d2);
    x *= rinv;
    y *= rinv;
    let frac_bias = f64::from_bits(4805340802404319232u64);
    let yp = frac_bias + y;
    // (int)Double.doubleToRawLongBits(yp): low 32 bits.
    let index = yp.to_bits() as u32 as i32;
    // Java would throw AIOOBE for out-of-range indices (cannot happen for finite inputs).
    let phi = ATAN_TABS[0][index as usize];
    let c_phi = ATAN_TABS[1][index as usize];
    let s_phi = yp - frac_bias;
    let sd = y * c_phi - x * s_phi;
    let d = (6.0 + sd * sd) * sd * 0.16666666666666666;
    let mut theta = phi + d;
    if steep {
        theta = (std::f64::consts::PI / 2.0) - theta;
    }
    if neg_x {
        theta = std::f64::consts::PI - theta;
    }
    if neg_y {
        theta = -theta;
    }
    theta
}

/// `Mth.invSqrt(float)` = `org.joml.Math.invsqrt(float)` = `1.0f / (float)Math.sqrt(r)`.
#[inline]
pub fn inv_sqrtf(x: f32) -> f32 {
    1.0f32 / ((x as f64).sqrt() as f32)
}

/// `Mth.invSqrt(double)` = `org.joml.Math.invsqrt(double)` = `1.0 / Math.sqrt(r)`.
#[inline]
pub fn inv_sqrt(x: f64) -> f64 {
    1.0 / x.sqrt()
}

/// `Mth.fastInvCubeRoot(float)`.
#[inline]
pub fn fast_inv_cube_root(x: f32) -> f32 {
    let mut i = x.to_bits() as i32;
    i = 1419967116i32.wrapping_sub(i / 3);
    let mut y = f32::from_bits(i as u32);
    y = 0.6666667f32 * y + 1.0f32 / (3.0f32 * y * y * x);
    0.6666667f32 * y + 1.0f32 / (3.0f32 * y * y * x)
}

/// `Mth.binarySearch(int, int, IntPredicate)`.
#[inline]
pub fn binary_search(mut from: i32, to: i32, mut condition: impl FnMut(i32) -> bool) -> i32 {
    let mut len = to - from;
    while len > 0 {
        let half = len / 2;
        let middle = from + half;
        if condition(middle) {
            len = half;
        } else {
            from = middle + 1;
            len -= half + 1;
        }
    }
    from
}

/// `Mth.lerpInt(float, int, int)`.
#[inline]
pub fn lerp_int(alpha: f32, p0: i32, p1: i32) -> i32 {
    p0 + floorf(alpha * (p1 - p0) as f32)
}

/// `Mth.lerp(float, float, float)`.
#[inline(always)]
pub fn lerpf(alpha: f32, p0: f32, p1: f32) -> f32 {
    p0 + alpha * (p1 - p0)
}

/// `Mth.lerp(double, double, double)`.
#[inline(always)]
pub fn lerp(alpha: f64, p0: f64, p1: f64) -> f64 {
    p0 + alpha * (p1 - p0)
}

/// `Mth.sign(double)`.
#[inline]
pub fn sign(number: f64) -> i32 {
    if number == 0.0 {
        0
    } else if number > 0.0 {
        1
    } else {
        -1
    }
}

/// `Mth.rotLerp(float, float, float)`.
#[inline]
pub fn rot_lerpf(a: f32, from: f32, to: f32) -> f32 {
    from + a * wrap_degreesf(to - from)
}

/// `Mth.rotLerp(double, double, double)`.
#[inline]
pub fn rot_lerp(a: f64, from: f64, to: f64) -> f64 {
    from + a * wrap_degrees(to - from)
}

/// `Mth.triangleWave(float, float)`.
#[inline]
pub fn triangle_wave(index: f32, period: f32) -> f32 {
    ((index % period - period * 0.5f32).abs() - period * 0.25f32) / (period * 0.25f32)
}

/// `Mth.square(float)`.
#[inline(always)]
pub fn squaref(x: f32) -> f32 {
    x * x
}

/// `Mth.square(double)`.
#[inline(always)]
pub fn square(x: f64) -> f64 {
    x * x
}

/// `Mth.clampedMap(double...)`.
#[inline]
pub fn clamped_map(value: f64, from_min: f64, from_max: f64, to_min: f64, to_max: f64) -> f64 {
    clamped_lerp(inverse_lerp(value, from_min, from_max), to_min, to_max)
}

/// `Mth.clampedMap(float...)`.
#[inline]
pub fn clamped_mapf(value: f32, from_min: f32, from_max: f32, to_min: f32, to_max: f32) -> f32 {
    clamped_lerpf(inverse_lerpf(value, from_min, from_max), to_min, to_max)
}

/// `Mth.map(double...)`.
#[inline]
pub fn map(value: f64, from_min: f64, from_max: f64, to_min: f64, to_max: f64) -> f64 {
    lerp(inverse_lerp(value, from_min, from_max), to_min, to_max)
}

/// `Mth.positiveCeilDiv(int, int)`.
#[inline]
pub fn positive_ceil_div(input: i32, divisor: i32) -> i32 {
    -java::floor_div(-input, divisor)
}

/// `Mth.lengthSquared(double, double)`.
#[inline(always)]
pub fn length_squared2(x: f64, y: f64) -> f64 {
    x * x + y * y
}

/// `Mth.length(double, double)`.
#[inline(always)]
pub fn length2(x: f64, y: f64) -> f64 {
    length_squared2(x, y).sqrt()
}

/// `Mth.length(float, float)`: `(float)Math.sqrt(lengthSquared((double)x, (double)y))`.
#[inline(always)]
pub fn length2f(x: f32, y: f32) -> f32 {
    length_squared2(x as f64, y as f64).sqrt() as f32
}

/// `Mth.length(float, float)` as of 26.3, where a `lengthSquared(float, float)` overload
/// exists: `(float)Math.sqrt((double)(x * x + y * y))` with the sum computed in float.
#[inline(always)]
pub fn length2f_26_3(x: f32, y: f32) -> f32 {
    ((x * x + y * y) as f64).sqrt() as f32
}

/// `Mth.length(float, float)` for the given version.
#[inline(always)]
pub fn length2f_ver(ver: crate::Ver, x: f32, y: f32) -> f32 {
    if ver >= crate::Ver::V26_3 {
        length2f_26_3(x, y)
    } else {
        length2f(x, y)
    }
}

/// `Mth.lengthSquared(double, double, double)`.
#[inline(always)]
pub fn length_squared3(x: f64, y: f64, z: f64) -> f64 {
    x * x + y * y + z * z
}

/// `Mth.length(double, double, double)`.
#[inline(always)]
pub fn length3(x: f64, y: f64, z: f64) -> f64 {
    length_squared3(x, y, z).sqrt()
}

/// `Mth.lengthSquared(float, float, float)`.
#[inline(always)]
pub fn length_squared3f(x: f32, y: f32, z: f32) -> f32 {
    x * x + y * y + z * z
}

/// `Mth.quantize(double, int)`.
#[inline]
pub fn quantize(value: f64, resolution: i32) -> i32 {
    floor(value / resolution as f64).wrapping_mul(resolution)
}
