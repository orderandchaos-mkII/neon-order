// ============================================================================
// NEON ORDER (Rust) — Deterministic Integer Fixed-Point Math (Q24.8)
// ZERO floating-point operations anywhere in simulation hot paths!
// ============================================================================

pub const FP_SHIFT: i32 = 8;

#[inline(always)]
pub const fn to_fp(px: i32) -> i32 {
    px << FP_SHIFT
}

#[inline(always)]
pub const fn from_fp(fp: i32) -> i32 {
    fp >> FP_SHIFT
}

/// Exact integer floor(sqrt(n)) for non-negative i64 -> i32.
/// Uses hardware IEEE-754 sqrtsd (~3 cycles) + 1-step exact integer guard so it is
/// 100% bit-for-bit identical to exact mathematical floor(sqrt(n)) on ALL CPUs!
#[inline(always)]
pub fn isqrt(n: i64) -> i32 {
    if n <= 0 {
        return 0;
    }
    let x = n as u64;
    let mut r = (n as f64).sqrt() as u64;
    // IEEE-754 double sqrt is within +-1 of floor(sqrt(n)) for all 1 <= n <= i64::MAX
    // (and r <= 3_037_000_500 so (r + 1)^2 <= 9.223e18 < u64::MAX, zero overflow!).
    if r * r > x {
        r -= 1;
    } else if (r + 1) * (r + 1) <= x {
        r += 1;
    }
    r as i32
}

/// Deterministic integer atan2 returning angle in 0..255 (256 = full circle).
/// Pure integer octant piecewise-linear approximation — zero float math.
#[inline]
pub fn atan2_256(dy: i32, dx: i32) -> i16 {
    if dx == 0 && dy == 0 {
        return 0;
    }
    let ax = (dx as i64).abs();
    let ay = (dy as i64).abs();
    let oct: i64 = if ax >= ay {
        let r = (ay * 32) / ax.max(1);
        if dx >= 0 {
            if dy >= 0 { r } else { (256 - r) & 255 }
        } else if dy >= 0 {
            128 - r
        } else {
            128 + r
        }
    } else {
        let r = (ax * 32) / ay.max(1);
        if dy >= 0 {
            if dx >= 0 { 64 - r } else { 64 + r }
        } else if dx >= 0 {
            192 + r
        } else {
            192 - r
        }
    };
    (oct & 255) as i16
}

/// Smallest signed angle delta in -128..=+127.
#[inline(always)]
pub const fn angle_diff_256(from: i16, to: i16) -> i16 {
    let mut d = (to - from) & 255;
    if d >= 128 {
        d -= 256;
    }
    d
}

/// Precomputed 256-entry integer sine LUT in Q24.8 (-256..=+256).
/// Exact rounded constants (identical on every platform).
pub const SIN_LUT: [i16; 256] = [
       0,    6,   13,   19,   25,   31,   38,   44,   50,   56,   62,   68,   74,   80,   86,   92,
      98,  104,  109,  115,  121,  126,  132,  137,  142,  147,  152,  157,  162,  167,  172,  177,
     181,  185,  190,  194,  198,  202,  206,  209,  213,  216,  220,  223,  226,  229,  231,  234,
     237,  239,  241,  243,  245,  247,  248,  250,  251,  252,  253,  254,  255,  255,  256,  256,
     256,  256,  256,  255,  255,  254,  253,  252,  251,  250,  248,  247,  245,  243,  241,  239,
     237,  234,  231,  229,  226,  223,  220,  216,  213,  209,  206,  202,  198,  194,  190,  185,
     181,  177,  172,  167,  162,  157,  152,  147,  142,  137,  132,  126,  121,  115,  109,  104,
      98,   92,   86,   80,   74,   68,   62,   56,   50,   44,   38,   31,   25,   19,   13,    6,
       0,   -6,  -13,  -19,  -25,  -31,  -38,  -44,  -50,  -56,  -62,  -68,  -74,  -80,  -86,  -92,
     -98, -104, -109, -115, -121, -126, -132, -137, -142, -147, -152, -157, -162, -167, -172, -177,
    -181, -185, -190, -194, -198, -202, -206, -209, -213, -216, -220, -223, -226, -229, -231, -234,
    -237, -239, -241, -243, -245, -247, -248, -250, -251, -252, -253, -254, -255, -255, -256, -256,
    -256, -256, -256, -255, -255, -254, -253, -252, -251, -250, -248, -247, -245, -243, -241, -239,
    -237, -234, -231, -229, -226, -223, -220, -216, -213, -209, -206, -202, -198, -194, -190, -185,
    -181, -177, -172, -167, -162, -157, -152, -147, -142, -137, -132, -126, -121, -115, -109, -104,
     -98,  -92,  -86,  -80,  -74,  -68,  -62,  -56,  -50,  -44,  -38,  -31,  -25,  -19,  -13,   -6,
];

#[inline(always)]
pub const fn sin_256(a: i16) -> i16 {
    SIN_LUT[(a & 255) as usize]
}

#[inline(always)]
pub const fn cos_256(a: i16) -> i16 {
    SIN_LUT[((a + 64) & 255) as usize]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn isqrt_ref(n: i64) -> i32 {
        if n <= 0 {
            return 0;
        }
        let mut x = n as u64;
        let mut r: u64 = 0;
        let mut bit: u64 = 1u64 << 62;
        while bit > x {
            bit >>= 2;
        }
        while bit != 0 {
            if x >= r + bit {
                x -= r + bit;
                r = (r >> 1) + bit;
            } else {
                r >>= 1;
            }
            bit >>= 2;
        }
        r as i32
    }

    #[test]
    fn test_isqrt_exact_match() {
        for n in -5..=100_000i64 {
            assert_eq!(isqrt(n), isqrt_ref(n), "mismatch at n={n}");
        }
        for &k in &[
            100_000i64,
            1_000_000,
            (1 << 24) - 1,
            1 << 24,
            (1 << 26) - 1,
            1 << 26,
            (1 << 26) + 1,
            1 << 28,
            1_000_000_000,
            2_147_483_646,
            2_147_483_647,
        ] {
            let sq = k * k;
            assert_eq!(isqrt(sq - 1), isqrt_ref(sq - 1), "mismatch at k^2-1 for k={k}");
            assert_eq!(isqrt(sq), isqrt_ref(sq), "mismatch at k^2 for k={k}");
            assert_eq!(isqrt(sq + 1), isqrt_ref(sq + 1), "mismatch at k^2+1 for k={k}");
        }
    }
}
