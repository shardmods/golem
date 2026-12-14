//! `Math.cos` (HotSpot x86-64 intrinsic) and `StrictMath.cos` (fdlibm) ports against
//! checksums the JVM produced over 100M pseudo-random float arguments in [-1.6, 1.6] rad
//! (`crates/sim/golden/tools/CosChecksum.java`, JDK 25.0.5 on amd64).

fn checksum(cos: fn(f64) -> f64, n: usize) -> u64 {
    let mut state: u64 = 0x9E3779B97F4A7C15;
    let mut acc: u64 = 0;
    for _ in 0..n {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let v = (state >> 40) as i32 - (1 << 23);
        let f = v as f32 * (1.6f32 / 8388608.0f32);
        acc = acc.wrapping_mul(31).wrapping_add(cos(f as f64).to_bits());
    }
    acc
}

#[test]
fn hotspot_x86_cos_matches_jvm_over_100m_arguments() {
    assert_eq!(checksum(golem_math::hotspot_x86::cos, 100_000_000), 0xd2b20f73623d0898);
}

#[test]
fn fdlibm_cos_matches_strictmath_over_100m_arguments() {
    assert_eq!(checksum(golem_math::fdlibm::cos, 100_000_000), 0x44a51170c5af1e05);
}
