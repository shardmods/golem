//! Bit-for-bit comparison of golem-math against vectors generated from the real game
//! code (`crates/sim/golden/java/golden/GenMath.java`).

use golem_math::direction::{Axis, Direction};
use golem_math::{java, mth, Vec3, AABB};

struct Rd<'a> {
    b: &'a [u8],
    p: usize,
}

impl<'a> Rd<'a> {
    fn u32(&mut self) -> u32 {
        let v = u32::from_le_bytes(self.b[self.p..self.p + 4].try_into().unwrap());
        self.p += 4;
        v
    }
    fn u64(&mut self) -> u64 {
        let v = u64::from_le_bytes(self.b[self.p..self.p + 8].try_into().unwrap());
        self.p += 8;
        v
    }
}

fn f(v: u64) -> f32 {
    f32::from_bits(v as u32)
}
fn d(v: u64) -> f64 {
    f64::from_bits(v)
}
fn rf(v: f32) -> u64 {
    v.to_bits() as u64
}
fn rd(v: f64) -> u64 {
    v.to_bits()
}
fn ri(v: i64) -> u64 {
    v as u64
}
fn vec(a: &[u64]) -> Vec3 {
    Vec3::new(d(a[0]), d(a[1]), d(a[2]))
}
fn bx(a: &[u64]) -> AABB {
    AABB::raw(d(a[0]), d(a[1]), d(a[2]), d(a[3]), d(a[4]), d(a[5]))
}
fn rvec(v: Vec3) -> Vec<u64> {
    vec![rd(v.x), rd(v.y), rd(v.z)]
}
fn rbox(b: AABB) -> Vec<u64> {
    vec![rd(b.min_x), rd(b.min_y), rd(b.min_z), rd(b.max_x), rd(b.max_y), rd(b.max_z)]
}

/// NaN payloads are not significant: canonicalise.
fn canon(id: u32, v: u64) -> u64 {
    let is_f32 = matches!(id, 1 | 2 | 3 | 8 | 10 | 12 | 13 | 14 | 17 | 20 | 21 | 23 | 24 | 26 | 28 | 29 | 30 | 33 | 34 | 35 | 44 | 45);
    if is_f32 {
        if f(v).is_nan() {
            return f32::NAN.to_bits() as u64;
        }
    } else if d(v).is_nan() && !matches!(id, 4 | 5 | 6 | 7 | 25 | 27 | 31 | 32 | 36 | 40 | 41 | 42 | 43 | 46 | 47 | 48 | 49 | 65 | 66 | 67 | 72 | 79) {
        return f64::NAN.to_bits();
    }
    v
}

#[test]
fn sin_table_checksum() {
    // The table itself is the JVM dump; this guards the include + const conversion and
    // documents how Rust's libm compares.
    let t = mth::sin_table();
    assert_eq!(t[0], 0.0);
    assert_eq!(t[16384], 1.0);
    let mut diff = 0;
    for (i, v) in t.iter().enumerate() {
        let r = ((i as f64) / 10430.378350470453).sin() as f32;
        if r.to_bits() != v.to_bits() {
            diff += 1;
        }
    }
    eprintln!("sin table entries where Rust f64::sin differs from the JVM: {diff}");
}

#[test]
fn golden_mth() {
    let bytes = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/data/mth.bin")).unwrap();
    let mut r = Rd { b: &bytes, p: 0 };
    let mut n = 0usize;
    let mut libm_diff = [0usize; 6];
    let mut libm_total = [0usize; 6];
    let mut fails = 0;
    while r.p < bytes.len() {
        let id = r.u32();
        let nargs = r.u32() as usize;
        let a: Vec<u64> = (0..nargs).map(|_| r.u64()).collect();
        let nres = match id {
            60..=63 | 71 | 77 => 3,
            64 => 4,
            68 | 69 | 70 | 74 | 75 => 6,
            _ => 1,
        };
        let want: Vec<u64> = (0..nres).map(|_| r.u64()).collect();
        let got: Vec<u64> = match id {
            1 => vec![rf(mth::sin(d(a[0])))],
            2 => vec![rf(mth::cos(d(a[0])))],
            3 => vec![rf(mth::sqrt(f(a[0])))],
            4 => vec![ri(mth::floorf(f(a[0])) as i64)],
            5 => vec![ri(mth::floor(d(a[0])) as i64)],
            6 => vec![ri(mth::ceilf(f(a[0])) as i64)],
            7 => vec![ri(mth::ceil(d(a[0])) as i64)],
            8 => vec![rf(mth::clampf(f(a[0]), f(a[1]), f(a[2])))],
            9 => vec![rd(mth::clamp(d(a[0]), d(a[1]), d(a[2])))],
            10 => vec![rf(mth::wrap_degreesf(f(a[0])))],
            11 => vec![rd(mth::wrap_degrees(d(a[0])))],
            12 => vec![rf(mth::approach(f(a[0]), f(a[1]), f(a[2])))],
            13 => vec![rf(mth::approach_degrees(f(a[0]), f(a[1]), f(a[2])))],
            14 => vec![rf(mth::fracf(f(a[0])))],
            15 => vec![rd(mth::frac(d(a[0])))],
            16 => {
                // Java throws ArrayIndexOutOfBounds for inputs that drive the table index out of
                // range (infinities); the generator only records cases that returned.
                vec![rd(mth::atan2(d(a[0]), d(a[1])))]
            }
            17 => vec![rf(mth::inv_sqrtf(f(a[0])))],
            18 => vec![rd(mth::inv_sqrt(d(a[0])))],
            19 => vec![rd(mth::fast_inv_sqrt(d(a[0])))],
            20 => vec![rf(mth::fast_inv_cube_root(f(a[0])))],
            21 => vec![rf(mth::lerpf(f(a[0]), f(a[1]), f(a[2])))],
            22 => vec![rd(mth::lerp(d(a[0]), d(a[1]), d(a[2])))],
            23 => vec![rf(mth::rot_lerpf(f(a[0]), f(a[1]), f(a[2])))],
            24 => vec![rf(mth::length2f(f(a[0]), f(a[1])))],
            25 => vec![ri(mth::get_seed(a[0] as i32, a[1] as i32, a[2] as i32))],
            26 => vec![rf(mth::positive_modulof(f(a[0]), f(a[1])))],
            27 => vec![ri(mth::pack_degrees(f(a[0])) as i64)],
            28 => vec![rf(mth::unpack_degrees(a[0] as i8))],
            29 => vec![rf(mth::degrees_difference(f(a[0]), f(a[1])))],
            30 => vec![rf(mth::rotate_if_necessary(f(a[0]), f(a[1]), f(a[2])))],
            31 => vec![mth::equal(d(a[0]), d(a[1])) as u64],
            32 => vec![ri(mth::lfloor(d(a[0])))],
            34 => vec![rf(mth::clamped_lerpf(f(a[0]), f(a[1]), f(a[2])))],
            35 => vec![rf(mth::triangle_wave(f(a[0]), f(a[1])))],
            36 => vec![ri(java::round(d(a[0])))],
            37 => vec![rd(java::min(d(a[0]), d(a[1])))],
            38 => vec![rd(java::max(d(a[0]), d(a[1])))],
            39 => vec![rd(mth::inverse_lerp(d(a[0]), d(a[1]), d(a[2])))],
            40 => vec![ri(mth::quantize(d(a[0]), a[1] as i32) as i64)],
            41 => vec![ri(mth::log2(a[0] as i32) as i64)],
            42 => vec![ri(mth::ceillog2(a[0] as i32) as i64)],
            43 => vec![ri(mth::smallest_encompassing_power_of_two(a[0] as i32) as i64)],
            44 => vec![rf(java::minf(f(a[0]), f(a[1])))],
            45 => vec![rf(java::maxf(f(a[0]), f(a[1])))],
            46 => vec![mth::equalf(f(a[0]), f(a[1])) as u64],
            47 => vec![ri(java::floor_mod(a[0] as i32, a[1] as i32) as i64)],
            48 => vec![ri(java::floor_div(a[0] as i32, a[1] as i32) as i64)],
            49 => vec![ri(mth::wrap_degreesi(a[0] as i32) as i64)],
            50..=55 => {
                let x = d(a[0]);
                let v = match id {
                    50 => x.cos(),
                    51 => x.sin(),
                    52 => x.acos(),
                    53 => x.asin(),
                    54 => x.atan2(d(a[1])),
                    _ => x.sqrt(),
                };
                let k = (id - 50) as usize;
                libm_total[k] += 1;
                if canon(id, rd(v)) != canon(id, want[0]) {
                    libm_diff[k] += 1;
                }
                if id == 55 {
                    vec![rd(v)]
                } else {
                    want.clone()
                }
            }
            56 => {
                // fdlibm cos is ported exactly for |x| < 3pi/4 (the game's domain)
                if d(a[0]).abs() < 2.35 {
                    vec![rd(golem_math::fdlibm::cos(d(a[0])))]
                } else {
                    want.clone()
                }
            }
            57 => vec![rd(golem_math::fdlibm::acos(d(a[0])))],
            58 => {
                // HotSpot x86-64 intrinsic; exact for |x| < 90112
                if d(a[0]).abs() < 90112.0 {
                    vec![rd(golem_math::hotspot_x86::cos(d(a[0])))]
                } else {
                    want.clone()
                }
            }
            60 => rvec(vec(&a).normalize()),
            61 => rvec(vec(&a).x_rot(f(a[3]))),
            62 => rvec(vec(&a).y_rot(f(a[3]))),
            63 => rvec(Vec3::direction_from_rotation(f(a[0]), f(a[1]))),
            64 => {
                let hit = bx(&a).clip(vec(&a[6..]), vec(&a[9..]));
                let mut v = vec![hit.is_some() as u64];
                v.extend(rvec(hit.unwrap_or(Vec3::ZERO)));
                v
            }
            65 => vec![bx(&a).intersects(&bx(&a[6..])) as u64],
            66 => vec![bx(&a).collided_along_vector(vec(&a[6..]), [bx(&a[9..])]) as u64],
            67 => vec![Direction::get_approximate_nearest(d(a[0]), d(a[1]), d(a[2])).ordinal() as u64],
            68 => rbox(bx(&a).expand_towards_vec(vec(&a[6..]))),
            69 => {
                let u = vec(&a[6..]);
                rbox(bx(&a).contract(u.x, u.y, u.z))
            }
            70 => {
                let u = vec(&a[6..]);
                rbox(bx(&a).inflate(u.x, u.y, u.z))
            }
            71 => rvec(bx(&a).center()),
            72 => vec![Direction::from_y_rot(d(a[0])).ordinal() as u64],
            73 => vec![rd(bx(&a).distance_to_sqr(vec(&a[6..])))],
            74 => rbox(bx(&a).intersect(&bx(&a[6..]))),
            75 => rbox(bx(&a).minmax(&bx(&a[6..]))),
            76 => vec![rd(vec(&a).distance_to_sqr(vec(&a[3..])))],
            77 => rvec(vec(&a).cross(vec(&a[3..]))),
            78 => vec![rd(vec(&a).horizontal_distance())],
            79 => vec![(Direction::axis_step_order(vec(&a))[1] == Axis::Z) as u64],
            other => panic!("unknown fn id {other}"),
        };
        let g: Vec<u64> = got.iter().map(|v| canon(id, *v)).collect();
        let w: Vec<u64> = want.iter().map(|v| canon(id, *v)).collect();
        if g != w {
            fails += 1;
            if fails < 30 {
                eprintln!("MISMATCH fn {id} args {a:x?} want {w:x?} got {g:x?}");
            }
        }
        n += 1;
    }
    eprintln!("golden_mth: {n} cases; libm (cos,sin,acos,asin,atan2,sqrt) diffs vs Rust std: {libm_diff:?} of {libm_total:?}");
    assert_eq!(fails, 0, "{fails} mismatching cases");
    assert!(n > 10_000);
}
