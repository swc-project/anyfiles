//! pixelmatch 8.0.0: the OKLab HyAB color metric. Semi-transparent pixels
//! blend with a hashed checkerboard or with white.

use std::sync::LazyLock;

use super::js::to_int32;
use super::{CompareOptions, Metric, SKIP_BLOCK};

/// The bits of `sRGB -> linear` for each byte value, as pixelmatch computes
/// them with `Math.pow` in JavaScript:
/// `c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4` with
/// `c = i / 255`. The table holds the bits, because `powf` of Rust can give a
/// different last bit on some platforms.
const LIN_BITS: [u64; 256] = [
    0x0000000000000000,
    0x3f33e45677c176f7,
    0x3f43e45677c176f7,
    0x3f4dd681b3a23272,
    0x3f53e45677c176f7,
    0x3f58dd6c15b1d4b4,
    0x3f5dd681b3a23272,
    0x3f6167cba8c94818,
    0x3f63e45677c176f7,
    0x3f6660e146b9a5d5,
    0x3f68dd6c15b1d4b4,
    0x3f6b6a31b5259c99,
    0x3f6e1e31d70c99dd,
    0x3f707c38bf8583a9,
    0x3f71fcc2beed6421,
    0x3f7390ffaf95e279,
    0x3f753936cc7bc928,
    0x3f76f5addb50c915,
    0x3f78c6a94031b561,
    0x3f7aac6c0fb97351,
    0x3f7ca7381f9f602b,
    0x3f7eb74e160978d0,
    0x3f806e76bbda92b8,
    0x3f818c2a5a8a8044,
    0x3f82b4e09b3f0ae3,
    0x3f83e8b7b3bde965,
    0x3f8527cd60af8b85,
    0x3f86723eea8d3709,
    0x3f87c8292a3db6b3,
    0x3f8929a88d67b521,
    0x3f8a96d91a8016bd,
    0x3f8c0fd67499fab6,
    0x3f8d94bbdefd740e,
    0x3f8f25a44089883f,
    0x3f9061551372c694,
    0x3f9135f3e4c2cce2,
    0x3f9210bb8642b172,
    0x3f92f1b8c1ae46bd,
    0x3f93d8f839b79c0b,
    0x3f94c6866b3e9fa4,
    0x3f95ba6fae794313,
    0x3f96b4c0380d2dee,
    0x3f97b5841a1bf3ac,
    0x3f98bcc74542addb,
    0x3f99ca95898dc8b5,
    0x3f9adefa9761c020,
    0x3f9bfa0200597bd9,
    0x3f9d1bb7381aec1f,
    0x3f9e442595227bca,
    0x3f9f73585185e1b5,
    0x3fa054ad45d76878,
    0x3fa0f31ba386ff26,
    0x3fa194fcb663747b,
    0x3fa23a55e62a662a,
    0x3fa2e32c8e148d11,
    0x3fa38f85fd21eacf,
    0x3fa43f67766310ff,
    0x3fa4f2d6313fa8d0,
    0x3fa5a9d759ba5ed0,
    0x3fa6647010b254ee,
    0x3fa722a56c2239ee,
    0x3fa7e47c775d2427,
    0x3fa8a9fa33494b07,
    0x3fa973239698b9cc,
    0x3faa3ffd8e001389,
    0x3fab108cfc6b7fbc,
    0x3fabe4d6bb31d522,
    0x3facbcdf9a4616f2,
    0x3fad98ac60675833,
    0x3fae7841cb4f16df,
    0x3faf5ba48fde2048,
    0x3fb0216cad240765,
    0x3fb096f2671eb815,
    0x3fb10e65c38a5192,
    0x3fb187c90bf8bce2,
    0x3fb2031e85f5d6da,
    0x3fb28068731a1952,
    0x3fb2ffa9111cb94b,
    0x3fb380e299e53f92,
    0x3fb40417439ca10f,
    0x3fb4894940bddbfb,
    0x3fb5107ac0261e59,
    0x3fb599aded247aac,
    0x3fb624e4ef892ed4,
    0x3fb6b221ebb4817e,
    0x3fb7416702a539d1,
    0x3fb7d2b65206b527,
    0x3fb86611f43e9e6a,
    0x3fb8fb7c007a4a70,
    0x3fb992f68abbbc89,
    0x3fba2c83a3e6566d,
    0x3fbac82559cb3644,
    0x3fbb65ddb7354604,
    0x3fbc05aec3f4fe5e,
    0x3fbca79a84ebe030,
    0x3fbd4ba2fc17a6a5,
    0x3fbdf1ca289d34b8,
    0x3fbe9a1206d34003,
    0x3fbf447c904cbb4e,
    0x3fbff10bbbe302c2,
    0x3fc04fe0bedfe5f1,
    0x3fc0a84fe3b36d8f,
    0x3fc101d443dfc06f,
    0x3fc15c6ed58eefdf,
    0x3fc1b8208da5fef0,
    0x3fc214ea5fc9514a,
    0x3fc272cd3e610123,
    0x3fc2d1ca1a9d1cfb,
    0x3fc331e1e479cdf5,
    0x3fc393158ac3674e,
    0x3fc3f565fb1a5fd5,
    0x3fc458d421f735df,
    0x3fc4bd60eaae3e73,
    0x3fc5230d3f736034,
    0x3fc589da095dbaa1,
    0x3fc5f1c8306b3a3c,
    0x3fc65ad89b841a2b,
    0x3fc6c50c307e53bf,
    0x3fc73063d420fc80,
    0x3fc79ce06a279303,
    0x3fc80a82d5453b5d,
    0x3fc8794bf727eb3f,
    0x3fc8e93cb07b8679,
    0x3fc95a55e0ecec0b,
    0x3fc9cc98672cf47e,
    0x3fca400520f3619c,
    0x3fcab49ceb01c003,
    0x3fcb2a60a1263b0a,
    0x3fcba1511e3e632d,
    0x3fcc196f3c39e76f,
    0x3fcc92bbd41d41fe,
    0x3fcd0d37be045851,
    0x3fcd88e3d1250f68,
    0x3fce05c0e3d1d3e0,
    0x3fce83cfcb7c16f0,
    0x3fcf03115cb6bfd3,
    0x3fcf83866b38924d,
    0x3fd00297e4ef4553,
    0x3fd044072557177a,
    0x3fd086115f6beb3a,
    0x3fd0c8b6fb5c735e,
    0x3fd10bf860ef039a,
    0x3fd14fd5f782a5a6,
    0x3fd1945026102997,
    0x3fd1d967532b31b1,
    0x3fd21f1be50339e7,
    0x3fd2656e41649ae3,
    0x3fd2ac5ecdb988f8,
    0x3fd2f3edef0b0ed8,
    0x3fd33c1c0a020438,
    0x3fd384e982e800b1,
    0x3fd3ce56bda84a81,
    0x3fd418641dd0c1bc,
    0x3fd463120692c7af,
    0x3fd4ae60dac4229d,
    0x3fd4fa50fcdfde15,
    0x3fd546e2cf0727a9,
    0x3fd59416b3022858,
    0x3fd5e1ed0a40daab,
    0x3fd6306635dbdd7b,
    0x3fd67f82969543a2,
    0x3fd6cf428cd96079,
    0x3fd71fa678bf915d,
    0x3fd770aeba0b042a,
    0x3fd7c25bb02b7ac5,
    0x3fd814adba3e0bd9,
    0x3fd867a5370de0b1,
    0x3fd8bb428514f067,
    0x3fd90f86027cb84e,
    0x3fd964700d1ef1b1,
    0x3fd9ba0102864521,
    0x3fda10393feefafd,
    0x3fda67192247a9be,
    0x3fdabea10631e195,
    0x3fdb16d14802d5ca,
    0x3fdb6faa43c403bb,
    0x3fdbc92c5533d785,
    0x3fdc2357d7c64e5d,
    0x3fdc7e2d26a596de,
    0x3fdcd9ac9cb2aef2,
    0x3fdd35d69485ffc5,
    0x3fdd92ab686ff782,
    0x3fddf02b7279a10d,
    0x3fde4e570c6539c5,
    0x3fdead2e8faec526,
    0x3fdf0cb2558c9ea4,
    0x3fdf6ce2b6f00983,
    0x3fdfcdc00c85bec2,
    0x3fe017a5575b3cb2,
    0x3fe048c17ad3c04b,
    0x3fe07a349c9d9837,
    0x3fe0abfee888c050,
    0x3fe0de208a4444c8,
    0x3fe11099ad5e83eb,
    0x3fe1436a7d456eef,
    0x3fe176932546ca12,
    0x3fe1aa13d0906bda,
    0x3fe1ddecaa307b85,
    0x3fe2121ddd15aece,
    0x3fe246a7940f86d1,
    0x3fe27b89f9ce8c4b,
    0x3fe2b0c538e48b07,
    0x3fe2e6597bc4cca0,
    0x3fe31c46ecc4528d,
    0x3fe3528db61a0f73,
    0x3fe3892e01df1fcc,
    0x3fe3c027fa0f01eb,
    0x3fe3f77bc887cd3b,
    0x3fe42f29970a68f8,
    0x3fe467318f3ac22d,
    0x3fe49f93daa00113,
    0x3fe4d850a2a4bde1,
    0x3fe51168109734e5,
    0x3fe54ada4da97a1b,
    0x3fe584a782f1ac23,
    0x3fe5becfd96a2698,
    0x3fe5f95379f1b3ed,
    0x3fe634328d4bbe97,
    0x3fe66f6d3c2081cf,
    0x3fe6ab03aefd39aa,
    0x3fe6e6f60e5452b1,
    0x3fe72344827d98f6,
    0x3fe75fef33b6669b,
    0x3fe79cf64a21d1e2,
    0x3fe7da59edc8dab0,
    0x3fe8181a469a9787,
    0x3fe856377c6c6224,
    0x3fe894b1b6fa0377,
    0x3fe8d3891de5df49,
    0x3fe912bdd8b91f45,
    0x3fe952500ee3dda5,
    0x3fe9923fe7bd4f67,
    0x3fe9d28d8a83edfc,
    0x3fea13391e5da09f,
    0x3fea5442ca57e52e,
    0x3fea95aab567f88f,
    0x3fead771066afec2,
    0x3feb1995e4262a69,
    0x3feb5c197546e3f8,
    0x3feb9efbe062f086,
    0x3febe23d4bf8981b,
    0x3fec25ddde6ecbbb,
    0x3fec69ddbe154af1,
    0x3fecae3d1124c90b,
    0x3fecf2fbfdbf11f1,
    0x3fed381aa9ef2e82,
    0x3fed7d993ba988d4,
    0x3fedc377d8cc0fd5,
    0x3fee09b6a71e5aa6,
    0x3fee5055cc51cbb4,
    0x3fee97556e01b351,
    0x3feedeb5b1b37216,
    0x3fef2676bcd69ade,
    0x3fef6e98b4c51466,
    0x3fefb71bbec33ab2,
    0x3ff0000000000000,
];

const CBRT_N: usize = 4096;
const CBRT_EXACT: usize = 8;
const CACHE_BITS: u32 = 12;
const CACHE_SHIFT: u32 = 32 - CACHE_BITS;
const CACHE_SIZE: usize = 1 << CACHE_BITS;
const FIBONACCI: u32 = 0x9e37_79b1;

/// Upper bounds of the HyAB distance of one step: two opaque colors that
/// differ by at most 1 in each channel. Each entry `(v, bound)` holds for
/// pairs whose channels are all `v` or more, up to the next entry. The
/// `step_bounds_cover_every_step` test checks the bounds against all 2^24
/// colors of this implementation.
const STEP_BOUNDS: [(usize, f64); 24] = [
    (0, 0.044664),
    (1, 0.021306),
    (2, 0.015339),
    (3, 0.012403),
    (4, 0.010756),
    (5, 0.009616),
    (6, 0.008663),
    (7, 0.008087),
    (8, 0.007591),
    (16, 0.007169),
    (32, 0.007152),
    (48, 0.006993),
    (64, 0.006794),
    (80, 0.006605),
    (96, 0.006434),
    (112, 0.006282),
    (128, 0.006148),
    (144, 0.006028),
    (160, 0.005920),
    (176, 0.005822),
    (192, 0.005733),
    (208, 0.005651),
    (224, 0.005575),
    (240, 0.005505),
];

const TOE_K1: f64 = 0.206;
const TOE_K2: f64 = 0.03;

/// The lookup tables of pixelmatch 8.
struct Tables {
    lin: [f64; 257],
    lms: [[f64; 256]; 9],
    cbrt: Vec<f64>,
    toe_k3: f64,
}

/// The tables are on the heap. A `LazyLock<Tables>` would store all 20 KiB of
/// them in the static, and the static would add 20 KiB to the binary file.
static TABLES: LazyLock<Box<Tables>> = LazyLock::new(|| {
    let mut lin = [0.0; 257];
    for (value, bits) in lin.iter_mut().zip(LIN_BITS) {
        *value = f64::from_bits(bits);
    }
    lin[256] = lin[255];
    let coefficients = [
        0.4122214708,
        0.2119034982,
        0.0883024619,
        0.5363325363,
        0.6806995451,
        0.2817188376,
        0.0514459929,
        0.1073969566,
        0.6299787005,
    ];
    let mut lms = [[0.0; 256]; 9];
    for (table, coefficient) in lms.iter_mut().zip(coefficients) {
        for (i, value) in table.iter_mut().enumerate() {
            *value = coefficient * lin[i];
        }
    }
    let cbrt = (0..CBRT_N + 2)
        .map(|i| js_cbrt(i as f64 / CBRT_N as f64))
        .collect();
    Box::new(Tables {
        lin,
        lms,
        cbrt,
        toe_k3: (1.0 + TOE_K1) / (1.0 + TOE_K2),
    })
});

/// `Math.cbrt` of V8, which is the `cbrt` of FreeBSD msun. A port gives the
/// same bits on every platform.
fn js_cbrt(x: f64) -> f64 {
    const B1: u32 = 715_094_163;
    const B2: u32 = 696_219_795;
    const P0: f64 = f64::from_bits(0x3ffe_03e6_0f61_e692);
    const P1: f64 = f64::from_bits(0xbffe_28e0_92f0_2420);
    const P2: f64 = f64::from_bits(0x3ff9_f160_4a49_d6c2);
    const P3: f64 = f64::from_bits(0xbfe8_44cb_bee7_51d9);
    const P4: f64 = f64::from_bits(0x3fc2_b000_d4e4_edd7);

    let bits = x.to_bits();
    let mut hx = (bits >> 32) as u32;
    let low = bits as u32;
    let sign = hx & 0x8000_0000;
    hx ^= sign;
    if hx >= 0x7ff0_0000 {
        return x + x;
    }
    let mut t = if hx < 0x0010_0000 {
        if (hx | low) == 0 {
            return x;
        }
        let t = f64::from_bits(0x4350_0000_u64 << 32) * x;
        let high = (t.to_bits() >> 32) as u32;
        f64::from_bits(u64::from(sign | ((high & 0x7fff_ffff) / 3 + B2)) << 32)
    } else {
        f64::from_bits(u64::from(sign | (hx / 3 + B1)) << 32)
    };
    let r = (t * t) * (t / x);
    t *= (P0 + r * (P1 + r * P2)) + ((r * r) * r) * (P3 + r * P4);
    t = f64::from_bits(t.to_bits().wrapping_add(0x8000_0000) & 0xffff_ffff_c000_0000);
    let s = t * t;
    let r = x / s;
    let w = t + t;
    let r = (r - t) / (w + r);
    t + t * r
}

impl Tables {
    /// `sRGB -> linear` of a fractional channel value, with linear
    /// interpolation of the table.
    fn lin_lut(&self, x: f64) -> f64 {
        let i = to_int32(x) as usize;
        self.lin[i] + (self.lin[i + 1] - self.lin[i]) * (x - i as f64)
    }

    /// The cube root over `[0, 1]`, from the table with linear interpolation.
    fn cbrt_lut(&self, x: f64) -> f64 {
        let t = x * CBRT_N as f64;
        let i = to_int32(t) as usize;
        if i < CBRT_EXACT {
            return js_cbrt(x);
        }
        self.cbrt[i] + (self.cbrt[i + 1] - self.cbrt[i]) * (t - i as f64)
    }

    /// The toe-corrected OKLab lightness from cube-rooted LMS values.
    fn lightness(&self, l: f64, m: f64, s: f64) -> f64 {
        let lightness = 0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s;
        let x = self.toe_k3 * lightness - TOE_K1;
        0.5 * (x + (x * x + 4.0 * TOE_K2 * self.toe_k3 * lightness).sqrt())
    }

    /// The cube-rooted LMS values and the lightness of an opaque color.
    fn opaque_lab(&self, r: u8, g: u8, b: u8) -> [f64; 4] {
        let (r, g, b) = (usize::from(r), usize::from(g), usize::from(b));
        let [l_r, m_r, s_r, l_g, m_g, s_g, l_b, m_b, s_b] = &self.lms;
        let l = self.cbrt_lut(l_r[r] + l_g[g] + l_b[b]);
        let m = self.cbrt_lut(m_r[r] + m_g[g] + m_b[b]);
        let s = self.cbrt_lut(s_r[r] + s_g[g] + s_b[b]);
        [l, m, s, self.lightness(l, m, s)]
    }

    /// The cube-rooted LMS values and the lightness of linear RGB.
    fn linear_lab(&self, lr: f64, lg: f64, lb: f64) -> [f64; 4] {
        let l = self.cbrt_lut(0.4122214708 * lr + 0.5363325363 * lg + 0.0514459929 * lb);
        let m = self.cbrt_lut(0.2119034982 * lr + 0.6806995451 * lg + 0.1073969566 * lb);
        let s = self.cbrt_lut(0.0883024619 * lr + 0.2817188376 * lg + 0.6299787005 * lb);
        [l, m, s, self.lightness(l, m, s)]
    }
}

/// Returns 0 when the HyAB distance is not more than `max_delta`, otherwise
/// 1, or -1 when the second pixel is darker.
fn oklab_hyab_delta(d_lr: f64, dl: f64, dm: f64, ds: f64, max_delta: f64) -> i8 {
    let rest = max_delta - d_lr.abs();
    if rest >= 0.0 {
        let da = 1.9779984951 * dl - 2.4285922050 * dm + 0.4505937099 * ds;
        let db = 0.0259040371 * dl + 0.7827717662 * dm - 0.8086757660 * ds;
        if da * da + db * db <= rest * rest {
            return 0;
        }
    }
    if d_lr > 0.0 { -1 } else { 1 }
}

/// For each smallest channel value `v`, the largest Chebyshev distance
/// between two opaque colors that is provably within `threshold`.
///
/// HyAB is a metric, so the distance of two colors is at most the sum of the
/// distances of the steps between them. Two colors at a Chebyshev distance
/// `d` have a path of `d` steps, and every color on the path has channels
/// between the channels of the two colors. Thus, when all channels of the two
/// colors are `v` or more, the distance is at most `d * bound(v)`. The margin
/// covers the rounding of the floating-point comparison.
fn step_limits(threshold: f64) -> [u8; 256] {
    let mut limits = [0; 256];
    for (i, &(start, bound)) in STEP_BOUNDS.iter().enumerate() {
        let end = STEP_BOUNDS.get(i + 1).map_or(256, |&(next, _)| next);
        let steps = (threshold * (1.0 - 1e-6) / bound).floor().clamp(0.0, 255.0);
        limits[start..end].fill(steps as u8);
    }
    limits
}

pub(super) struct Pixelmatch8 {
    tables: &'static Tables,
    threshold: f64,
    step_limits: [u8; 256],
    checkerboard: bool,
    cache_keys: Vec<u32>,
    cache_values: Vec<[f64; 4]>,
}

impl Pixelmatch8 {
    pub(super) fn new(options: &CompareOptions<'_>) -> Self {
        Self {
            tables: &TABLES,
            threshold: options.threshold,
            step_limits: step_limits(options.threshold),
            checkerboard: options.checkerboard,
            cache_keys: Vec::new(),
            cache_values: Vec::new(),
        }
    }

    /// The OKLab values of an opaque color, from a direct-mapped cache.
    fn cached_lab(&mut self, r: u8, g: u8, b: u8) -> [f64; 4] {
        if self.cache_keys.is_empty() {
            self.cache_keys = vec![0; CACHE_SIZE];
            self.cache_values = vec![[0.0; 4]; CACHE_SIZE];
        }
        let key = u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b);
        let slot = (key.wrapping_mul(FIBONACCI) >> CACHE_SHIFT) as usize;
        if self.cache_keys[slot] == key + 1 {
            return self.cache_values[slot];
        }
        let value = self.tables.opaque_lab(r, g, b);
        self.cache_keys[slot] = key + 1;
        self.cache_values[slot] = value;
        value
    }

    fn transparent_delta(&self, k: usize, p1: [u8; 4], p2: [u8; 4]) -> i8 {
        let (mut rb, mut gb, mut bb) = (255.0, 255.0, 255.0);
        if self.checkerboard {
            // One of 8 dark or light background colors for each pixel, from
            // the top 3 bits of a Fibonacci hash of the pixel index.
            let h = ((k as u32 as i32) >> 2).wrapping_mul(FIBONACCI as i32) as u32;
            rb = f64::from(48 + 159 * (h >> 31));
            gb = f64::from(48 + 159 * ((h >> 30) & 1));
            bb = f64::from(48 + 159 * ((h >> 29) & 1));
        }
        let [r1, g1, b1, a1] = p1.map(f64::from);
        let [r2, g2, b2, a2] = p2.map(f64::from);
        let t = self.tables;
        let lab1 = t.linear_lab(
            t.lin_lut((r1 * a1 + rb * (255.0 - a1)) / 255.0),
            t.lin_lut((g1 * a1 + gb * (255.0 - a1)) / 255.0),
            t.lin_lut((b1 * a1 + bb * (255.0 - a1)) / 255.0),
        );
        let lab2 = t.linear_lab(
            t.lin_lut((r2 * a2 + rb * (255.0 - a2)) / 255.0),
            t.lin_lut((g2 * a2 + gb * (255.0 - a2)) / 255.0),
            t.lin_lut((b2 * a2 + bb * (255.0 - a2)) / 255.0),
        );
        delta_of(lab1, lab2, self.threshold)
    }
}

fn delta_of(lab1: [f64; 4], lab2: [f64; 4], max_delta: f64) -> i8 {
    let [l1, m1, s1, lr1] = lab1;
    let [l2, m2, s2, lr2] = lab2;
    oklab_hyab_delta(lr1 - lr2, l1 - l2, m1 - m2, s1 - s2, max_delta)
}

fn read(img: &[u8], pos: usize) -> [u8; 4] {
    [img[pos], img[pos + 1], img[pos + 2], img[pos + 3]]
}

impl Metric for Pixelmatch8 {
    fn within_threshold(&self, p1: [u8; 4], p2: [u8; 4]) -> bool {
        if p1[3] != 255 || p2[3] != 255 {
            return false;
        }
        let mut distance = 0;
        let mut min = 255;
        for c in 0..3 {
            distance = distance.max(p1[c].abs_diff(p2[c]));
            min = min.min(p1[c]).min(p2[c]);
        }
        distance <= self.step_limits[usize::from(min)]
    }

    #[inline(always)]
    fn block_within_threshold(
        &self,
        b1: &[[u8; 4]; SKIP_BLOCK],
        b2: &[[u8; 4]; SKIP_BLOCK],
    ) -> bool {
        let mut diff_or = 0u8;
        let mut alpha_and = 255u8;
        let mut max_distance = 0u8;
        let mut min_channel = 255u8;
        for (&p1, &p2) in b1.iter().zip(b2) {
            diff_or |= (p1[0] ^ p2[0]) | (p1[1] ^ p2[1]) | (p1[2] ^ p2[2]) | (p1[3] ^ p2[3]);
            alpha_and &= p1[3] & p2[3];
            let d = p1[0]
                .abs_diff(p2[0])
                .max(p1[1].abs_diff(p2[1]))
                .max(p1[2].abs_diff(p2[2]));
            let m = p1[0].min(p1[1]).min(p1[2]).min(p2[0]).min(p2[1]).min(p2[2]);
            max_distance = max_distance.max(d);
            min_channel = min_channel.min(m);
        }
        diff_or == 0
            || (alpha_and == 255 && max_distance <= self.step_limits[usize::from(min_channel)])
    }

    fn delta(&mut self, img1: &[u8], img2: &[u8], pos: usize) -> i8 {
        let p1 = read(img1, pos);
        let p2 = read(img2, pos);
        if p1[3] == 255 && p2[3] == 255 {
            let lab1 = self.cached_lab(p1[0], p1[1], p1[2]);
            let lab2 = self.cached_lab(p2[0], p2[1], p2[2]);
            return delta_of(lab1, lab2, self.threshold);
        }
        self.transparent_delta(pos, p1, p2)
    }

    fn brightness(&self, img: &[u8], center: usize, neighbor: usize) -> f64 {
        let [r1, g1, b1, a1] = read(img, center).map(f64::from);
        let [r2, g2, b2, a2] = read(img, neighbor).map(f64::from);
        let mut dr = r1 - r2;
        let mut dg = g1 - g2;
        let mut db = b1 - b2;
        let da = a1 - a2;
        if dr == 0.0 && dg == 0.0 && db == 0.0 && da == 0.0 {
            return 0.0;
        }
        if a1 < 255.0 || a2 < 255.0 {
            dr = (r1 * a1 - r2 * a2 - 255.0 * da) / 255.0;
            dg = (g1 * a1 - g2 * a2 - 255.0 * da) / 255.0;
            db = (b1 * a1 - b2 * a2 - 255.0 * da) / 255.0;
            let d = dr * 0.29889531 + dg * 0.58662247 + db * 0.11448223;
            return if d == 0.0 && da != 0.0 { da / 2.0 } else { d };
        }
        dr * 0.29889531 + dg * 0.58662247 + db * 0.11448223
    }

    #[inline(always)]
    fn gray(img: &[u8], pos: usize, alpha: f64) -> f64 {
        let [r, g, b, a] = read(img, pos).map(f64::from);
        255.0 + (r * 0.29889531 + g * 0.58662247 + b * 0.11448223 - 255.0) * alpha * a / 255.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cbrt_matches_v8() {
        // Values of Math.cbrt in Node.js 24.
        let cases: [(f64, u64); 6] = [
            (0.5, 0x3fe9_65fe_a53d_6e3d),
            (1.0 / 4096.0, 0x3fb0_0000_0000_0000),
            (1e-310, 0x2a7a_9d1b_0b5d_7427),
            (27.0, 0x4008_0000_0000_0000),
            (-8.0, 0xc000_0000_0000_0000),
            (0.0, 0),
        ];
        for (x, bits) in cases {
            assert_eq!(js_cbrt(x).to_bits(), bits, "cbrt({x:e})");
        }
    }

    /// The HyAB distance of two opaque colors, as `oklab_hyab_delta`
    /// computes it.
    fn hyab(a: [f64; 4], b: [f64; 4]) -> f64 {
        let (dl, dm, ds) = (a[0] - b[0], a[1] - b[1], a[2] - b[2]);
        let da = 1.9779984951 * dl - 2.4285922050 * dm + 0.4505937099 * ds;
        let db = 0.0259040371 * dl + 0.7827717662 * dm - 0.8086757660 * ds;
        (a[3] - b[3]).abs() + (da * da + db * db).sqrt()
    }

    /// For each channel value `v`, the largest HyAB distance of two opaque
    /// colors that differ by at most 1 in each channel and whose channels are
    /// all `v` or more. Checks all 2^24 colors.
    fn exact_step_bounds() -> Vec<f64> {
        use rayon::prelude::*;
        let plane = |r: usize| -> Vec<[f64; 4]> {
            (0..1 << 16)
                .map(|i| TABLES.opaque_lab(r as u8, (i >> 8) as u8, i as u8))
                .collect()
        };
        // Each direction once: the first non-zero step is +1.
        let mut directions = vec![(0, 0, 1)];
        directions.extend((-1..=1).map(|db| (0, 1, db)));
        directions.extend((-1..=1).flat_map(|dg| (-1..=1).map(move |db| (1, dg, db))));
        let by_min = (0..256usize)
            .into_par_iter()
            .map(|r| {
                let (current, next) = (plane(r), plane((r + 1).min(255)));
                let mut by_min = vec![0.0f64; 256];
                for g in 0..256i32 {
                    for b in 0..256i32 {
                        for &(dr, dg, db) in &directions {
                            let (g2, b2) = (g + dg, b + db);
                            if r + dr > 255 || !(0..256).contains(&g2) || !(0..256).contains(&b2) {
                                continue;
                            }
                            let other = if dr == 0 { &current } else { &next };
                            let d = hyab(
                                current[(g * 256 + b) as usize],
                                other[(g2 * 256 + b2) as usize],
                            );
                            let v = (r as i32).min(g).min(b).min(g2).min(b2) as usize;
                            by_min[v] = by_min[v].max(d);
                        }
                    }
                }
                by_min
            })
            .reduce(
                || vec![0.0; 256],
                |a, b| a.iter().zip(&b).map(|(x, y)| x.max(*y)).collect(),
            );
        // The largest distance with all channels `v` or more.
        let mut bounds = by_min;
        for v in (0..255).rev() {
            bounds[v] = bounds[v].max(bounds[v + 1]);
        }
        bounds
    }

    #[test]
    fn step_bounds_cover_every_step() {
        let exact = exact_step_bounds();
        for (i, &(start, bound)) in STEP_BOUNDS.iter().enumerate() {
            let end = STEP_BOUNDS.get(i + 1).map_or(256, |&(next, _)| next);
            for (v, &exact) in exact.iter().enumerate().take(end).skip(start) {
                assert!(bound >= exact, "v = {v}: {bound} < {exact}");
            }
        }
    }

    #[test]
    fn step_limits_never_hide_a_difference() {
        let mut rng = 0x2545_f491_4f6c_dd1du64;
        let mut next = || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };
        for threshold in [0.0, 0.01, 0.05, 0.1, 0.2, 0.5, 1.0] {
            let options = CompareOptions {
                threshold,
                ..CompareOptions::default()
            };
            let mut metric = Pixelmatch8::new(&options);
            let mut within = 0;
            for _ in 0..200_000 {
                let bits = next();
                let p1 = [bits as u8, (bits >> 8) as u8, (bits >> 16) as u8, 255];
                // A distance up to 32, often near the limit.
                let shift =
                    |c: u8, bits: u64| (i32::from(c) + (bits % 65) as i32 - 32).clamp(0, 255) as u8;
                let p2 = [
                    shift(p1[0], bits >> 24),
                    shift(p1[1], bits >> 32),
                    shift(p1[2], bits >> 40),
                    255,
                ];
                if p1 == p2 || !metric.within_threshold(p1, p2) {
                    continue;
                }
                within += 1;
                assert_eq!(metric.delta(&p1, &p2, 0), 0, "{p1:?} {p2:?} {threshold}");
            }
            if threshold == 0.0 {
                assert_eq!(within, 0);
            } else if threshold >= 0.05 {
                assert!(within > 0, "{threshold}");
            }
        }
        let metric = Pixelmatch8::new(&CompareOptions::default());
        // Semi-transparent colors use the exact metric.
        assert!(!metric.within_threshold([90, 90, 90, 254], [90, 90, 91, 254]));
        // Near black, one step can be over the default threshold of 0.1.
        assert!(metric.within_threshold([0, 0, 0, 255], [1, 2, 0, 255]));
        assert!(!metric.within_threshold([0, 0, 0, 255], [3, 0, 0, 255]));
    }
}
