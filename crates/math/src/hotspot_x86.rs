//! `Math.cos` as HotSpot computes it on x86-64: the `StubGenerator::generate_libmCos`
//! intrinsic (Intel LIBM, `src/hotspot/cpu/x86/stubGenerator_x86_64_cos.cpp`), which the
//! interpreter, C1 and C2 all call for `java.lang.Math.cos`.
//!
//! It is *not* fdlibm: it differs from `StrictMath.cos` in the last bit for about 0.07% of
//! arguments. This is a transliteration of the stub's SSE2 instruction sequence (no FMA is
//! used by the stub), with the 64-entry `Ctable` taken from the JDK's `libjvm.so`.
//!
//! Only the paths the game can reach are ported exactly: `|x| < 2^-252` (returns `1 - |x|`)
//! and the main path `2^-252 <= |x| < 90112`. Larger arguments (the Payne-Hanek reduction
//! path of the stub) fall back to fdlibm and are not bit-exact.

/// `Ctable`: for `M` in `0..64`, `B = M*pi/32`: `[C_hl, S_hi, S_lo, sigma]` with
/// `sigma` the power of two closest to `cos(B)`, `C_hl = cos(B) - sigma`,
/// `S_hi + S_lo = sin(B)`.
static CTABLE: [[f64; 4]; 64] = {
    let bytes = include_bytes!("../data/x86_sincos_ctable.bin");
    let mut out = [[0.0f64; 4]; 64];
    let mut i = 0;
    while i < 64 {
        let mut j = 0;
        while j < 4 {
            let o = (i * 4 + j) * 8;
            out[i][j] = f64::from_bits(u64::from_le_bytes([
                bytes[o],
                bytes[o + 1],
                bytes[o + 2],
                bytes[o + 3],
                bytes[o + 4],
                bytes[o + 5],
                bytes[o + 6],
                bytes[o + 7],
            ]));
            j += 1;
        }
        i += 1;
    }
    out
};

const PI32INV: f64 = f64::from_bits(0x40245f306dc9c883);
const P_1: f64 = f64::from_bits(0x3fb921fb54400000);
const P_2: f64 = f64::from_bits(0x3d90b4611a600000);
const P_3: f64 = f64::from_bits(0x3b63198a2e037073);
/// Polynomial coefficients as `(low lane, high lane)`: the low lane is the sine series,
/// the high lane the cosine series.
const SC_4: (f64, f64) = (f64::from_bits(0x3ec71de3a556c734), f64::from_bits(0x3efa01a01a01a01a));
const SC_3: (f64, f64) = (f64::from_bits(0xbf2a01a01a01a01a), f64::from_bits(0xbf56c16c16c16c17));
const SC_2: (f64, f64) = (f64::from_bits(0x3f81111111111111), f64::from_bits(0x3fa5555555555555));
const SC_1: (f64, f64) = (f64::from_bits(0xbfc5555555555555), f64::from_bits(0xbfe0000000000000));

/// `Math.cos(x)` on x86-64 HotSpot.
pub fn cos(x: f64) -> f64 {
    // movl(rax, Address(rsp, 12)); andl(rax, 0x7fff0000); subl(rax, 0x30300000); cmpl(rax, 0x10c50000)
    let hi = (x.to_bits() >> 32) as u32;
    let rax = (hi & 0x7fff_0000).wrapping_sub(0x3030_0000);
    if rax > 0x10c5_0000 {
        // L_2TAG_PACKET_0_0_1
        if (rax as i32) > 0x10c5_0000 {
            // |x| >= 90112, Inf or NaN: Payne-Hanek path of the stub (not ported bit-exactly)
            return crate::fdlibm::cos(x);
        }
        // |x| < 2^-252: 1 - |x|
        return 1.0 - x.abs();
    }
    let y = PI32INV * x;
    // por(ONEHALF, SIGN_MASK & x): copysign(0.5, x)
    let half = f64::from_bits(0.5f64.to_bits() | (x.to_bits() & 0x8000_0000_0000_0000));
    let y = y + half;
    // cvttsd2sil / cvtsi2sdl
    let n_int = y as i32;
    let n = n_int as f64;
    let m_1 = P_1 * n;
    // addq(rdx, 1865232); andq(rdx, 63)
    let idx = ((n_int as i64 + 1865232) & 63) as usize;
    let [c_hl, s_hi, s_lo, sigma] = CTABLE[idx];
    let m_2 = P_2 * n;
    let r_1 = x - m_1;
    let m_3 = n * P_3;
    let r = r_1 - m_2;
    // mulpd(xmm5 = SC_4, (r_1, r_1))
    let mut p5 = (SC_4.0 * r_1, SC_4.1 * r_1);
    let mut x7 = s_hi * r;
    let c_1 = r_1 - r;
    // mulpd(xmm5, (r, r))
    p5 = (p5.0 * r, p5.1 * r);
    let r2 = r * r;
    let c_2 = c_1 - m_2;
    let neg_c = m_3 - c_2;
    let cs = c_hl + sigma;
    // subsd(xmm7, xmm2): S_hi * r - (C_hl + sigma)
    x7 -= cs;
    let cs_r = cs * r;
    // mulpd(xmm6 = SC_2, (r2, r2))
    let mut p6 = (SC_2.0 * r2, SC_2.1 * r2);
    let rs = sigma * r;
    // mulpd(xmm2 = ((C_hl + sigma) * r, S_hi), (r2, r2))
    let p2 = (cs_r * r2, s_hi * r2);
    let r4 = r2 * r2;
    // addpd(xmm5, SC_3)
    p5 = (p5.0 + SC_3.0, p5.1 + SC_3.1);
    let med = r * c_hl;
    // addpd(xmm6, SC_1)
    p6 = (p6.0 + SC_1.0, p6.1 + SC_1.1);
    // mulpd(xmm5, (r4, r4))
    p5 = (p5.0 * r4, p5.1 * r4);
    let res_int = rs + s_hi;
    // mulpd(xmm1 = (-c, N), xmm7 = (-d, 0))
    let mut x1 = neg_c * x7;
    let res_hi = med + res_int;
    // addpd(xmm6, xmm5)
    p6 = (p6.0 + p5.0, p6.1 + p5.1);
    let k_0 = s_hi - res_int;
    let k_1 = res_int - res_hi;
    x1 += s_lo;
    // mulpd(xmm6, xmm2)
    p6 = (p6.0 * p2.0, p6.1 * p2.1);
    let mut x0 = rs + k_0;
    let k_3 = k_1 + med;
    x0 += x1;
    x0 += k_3;
    x0 += p6.0;
    x0 += p6.1;
    x0 += res_hi;
    x0
}
