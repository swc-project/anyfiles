//! The unnormalized DCT-II of `scipy.fftpack.dct`.
//!
//! SciPy computes the transform with the ducc0 FFT library. This module ports
//! the code path that SciPy 1.18 takes for the lengths that
//! [`is_supported_length`] accepts: `T_dcst23` (type 2) on top of the real
//! backward FFT `pocketfft_r`, with the radix-2, 3, 4, and 5 passes and the
//! generic pass for other prime factors. Each operation is in the order of the
//! C++ code, so that the results are the same, bit for bit, as on x86-64.
//! The twiddles use the `sin` and `cos` of [`super::trig`], which give the
//! results of glibc on every target. This matters for images with flat areas: there, most coefficients are
//! exactly zero, and the hash compares them with their median.

/// The largest length of [`Dct2`].
pub(crate) const MAX_LENGTH: usize = 1024;

/// Returns `true` when [`Dct2`] supports the length `n`.
///
/// ducc0 uses other algorithms (Bluestein, or a complex FFT of half the
/// length) for a prime factor of 135 or more, and for an even length over
/// 1000 with a prime factor over 5. This port does not have them, so it
/// accepts the lengths from 1 to 1000 with no prime factor over 131, and
/// 1024.
pub(crate) fn is_supported_length(n: usize) -> bool {
    if n == MAX_LENGTH {
        return true;
    }
    if n == 0 || n > 1000 {
        return false;
    }
    factorize(n).into_iter().all(|factor| factor < 135)
}

/// The factors of `n` in the order of `rfftpass::factorize`: the factors 4
/// first, then one factor 2 moved to the front, then the odd factors in
/// increasing order.
fn factorize(mut n: usize) -> Vec<usize> {
    let mut factors = Vec::new();
    while n & 3 == 0 {
        factors.push(4);
        n >>= 2;
    }
    if n & 1 == 0 {
        n >>= 1;
        factors.push(2);
        let last = factors.len() - 1;
        factors.swap(0, last);
    }
    let mut divisor = 3;
    while divisor * divisor <= n {
        while n.is_multiple_of(divisor) {
            factors.push(divisor);
            n /= divisor;
        }
        divisor += 2;
    }
    if n > 1 {
        factors.push(n);
    }
    factors
}

/// `0.25L * pi / n` as ducc0 computes it on x86-64: in 80-bit extended
/// precision, then rounded to `f64`. The function emulates both roundings
/// with integers.
fn unity_angle(n: usize) -> f64 {
    // pi rounded to a 64-bit significand: PI_LD * 2^-62.
    const PI_LD: u128 = 0xC90F_DAA2_2168_C235;
    let numerator = PI_LD << 64;
    let divisor = 4 * n as u128;
    let quotient = numerator / divisor;
    let remainder = numerator % divisor;
    // The value is (quotient + remainder / divisor) * 2^-126.
    let bits = 128 - quotient.leading_zeros();
    let shift = bits - 64;
    let mut mantissa = (quotient >> shift) as u64;
    let mut exponent = shift as i32 - 126;
    let dropped = quotient & ((1u128 << shift) - 1);
    let half = 1u128 << (shift - 1);
    let round_up = dropped > half || (dropped == half && (remainder != 0 || mantissa & 1 == 1));
    if round_up {
        mantissa = match mantissa.checked_add(1) {
            Some(value) => value,
            None => {
                exponent += 1;
                1 << 63
            }
        };
    }
    // Round the 64-bit significand to 53 bits, half to even.
    let low = mantissa & 0x7ff;
    let mut significand = mantissa >> 11;
    exponent += 11;
    if low > 0x400 || (low == 0x400 && significand & 1 == 1) {
        significand += 1;
        if significand == 1 << 53 {
            significand >>= 1;
            exponent += 1;
        }
    }
    // The exponent is far from the subnormal range for the lengths here.
    significand as f64 * f64::from_bits(((1023 + exponent) as u64) << 52)
}

/// The roots of unity of ducc0 (`UnityRoots`). Entry `i` is
/// `exp(2 pi i / n)`, computed from two tables as ducc0 does.
struct UnityRoots {
    n: usize,
    shift: u32,
    mask: usize,
    v1: Vec<(f64, f64)>,
    v2: Vec<(f64, f64)>,
}

impl UnityRoots {
    fn new(n: usize) -> Self {
        let ang = unity_angle(n);
        let nval = (n + 2) / 2;
        let mut shift = 1;
        while (1usize << shift) * (1usize << shift) < nval {
            shift += 1;
        }
        let mask = (1usize << shift) - 1;
        let mut v1 = Vec::with_capacity(mask + 1);
        v1.push((1.0, 0.0));
        for i in 1..=mask {
            v1.push(calc(i, n, ang));
        }
        let v2_len = (nval + mask) / (mask + 1);
        let mut v2 = Vec::with_capacity(v2_len);
        v2.push((1.0, 0.0));
        for i in 1..v2_len {
            v2.push(calc(i * (mask + 1), n, ang));
        }
        Self {
            n,
            shift,
            mask,
            v1,
            v2,
        }
    }

    fn get(&self, index: usize) -> (f64, f64) {
        if 2 * index <= self.n {
            let (a, b) = (self.v1[index & self.mask], self.v2[index >> self.shift]);
            (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0)
        } else {
            let index = self.n - index;
            let (a, b) = (self.v1[index & self.mask], self.v2[index >> self.shift]);
            (a.0 * b.0 - a.1 * b.1, -(a.0 * b.1 + a.1 * b.0))
        }
    }
}

/// `UnityRoots::calc`: `exp(2 pi i x / n)` from the sine and the cosine of
/// an angle in the first octant.
fn calc(x: usize, n: usize, ang: f64) -> (f64, f64) {
    let at = |x: usize| x as f64 * ang;
    let (sin, cos) = (super::trig::sin, super::trig::cos);
    let mut x = x << 3;
    if x < 4 * n {
        if x < 2 * n {
            if x < n {
                return (cos(at(x)), sin(at(x)));
            }
            return (sin(at(2 * n - x)), cos(at(2 * n - x)));
        }
        x -= 2 * n;
        if x < n {
            return (-sin(at(x)), cos(at(x)));
        }
        return (-cos(at(2 * n - x)), sin(at(2 * n - x)));
    }
    x = 8 * n - x;
    if x < 2 * n {
        if x < n {
            return (cos(at(x)), -sin(at(x)));
        }
        return (sin(at(2 * n - x)), -cos(at(2 * n - x)));
    }
    x -= 2 * n;
    if x < n {
        return (-sin(at(x)), -cos(at(x)));
    }
    (-cos(at(2 * n - x)), -sin(at(2 * n - x)))
}

/// One pass of the backward real FFT.
struct Pass {
    l1: usize,
    ido: usize,
    ip: usize,
    wa: Vec<f64>,
    csarr: Vec<f64>,
}

impl Pass {
    fn new(l1: usize, ido: usize, ip: usize, roots: &UnityRoots) -> Self {
        let n = ip * l1 * ido;
        let rfct = roots.n / n;
        let mut wa = vec![0.0; (ip - 1) * (ido - 1)];
        for j in 1..ip {
            for i in 1..=(ido - 1) / 2 {
                let value = roots.get(rfct * j * l1 * i);
                wa[(j - 1) * (ido - 1) + 2 * i - 2] = value.0;
                wa[(j - 1) * (ido - 1) + 2 * i - 1] = value.1;
            }
        }
        let mut csarr = Vec::new();
        if ip > 5 {
            csarr = vec![0.0; 2 * ip];
            csarr[0] = 1.0;
            let (mut i, mut ic) = (2, 2 * ip - 2);
            while i <= ic {
                let value = roots.get(i / 2 * rfct * (n / ip));
                csarr[i] = value.0;
                csarr[i + 1] = value.1;
                csarr[ic] = value.0;
                csarr[ic + 1] = -value.1;
                i += 2;
                ic -= 2;
            }
        }
        Self {
            l1,
            ido,
            ip,
            wa,
            csarr,
        }
    }

    /// Runs the pass. The result is in `ch`. The generic pass also uses `cc`
    /// as scratch space.
    fn run(&self, cc: &mut [f64], ch: &mut [f64]) {
        match self.ip {
            2 => radb2(self.l1, self.ido, &self.wa, cc, ch),
            3 => radb3(self.l1, self.ido, &self.wa, cc, ch),
            4 => radb4(self.l1, self.ido, &self.wa, cc, ch),
            5 => radb5(self.l1, self.ido, &self.wa, cc, ch),
            _ => radbg(self.l1, self.ido, self.ip, &self.wa, &self.csarr, cc, ch),
        }
    }
}

/// `MULPM`: `(a, b) = (c * e + d * f, c * f - d * e)`.
#[inline]
fn mulpm(c: f64, d: f64, e: f64, f: f64) -> (f64, f64) {
    (c * e + d * f, c * f - d * e)
}

fn radb2(l1: usize, ido: usize, wa: &[f64], cc: &[f64], ch: &mut [f64]) {
    const IP: usize = 2;
    let cci = |a: usize, b: usize, c: usize| a + ido * (b + IP * c);
    let chi = |a: usize, b: usize, c: usize| a + ido * (b + l1 * c);
    for k in 0..l1 {
        let (x, y) = (cc[cci(0, 0, k)], cc[cci(ido - 1, 1, k)]);
        ch[chi(0, k, 0)] = x + y;
        ch[chi(0, k, 1)] = x - y;
    }
    if ido & 1 == 0 {
        for k in 0..l1 {
            ch[chi(ido - 1, k, 0)] = 2.0 * cc[cci(ido - 1, 0, k)];
            ch[chi(ido - 1, k, 1)] = -2.0 * cc[cci(0, 1, k)];
        }
    }
    if ido <= 2 {
        return;
    }
    for k in 0..l1 {
        for i in (2..ido).step_by(2) {
            let ic = ido - i;
            let (x, y) = (cc[cci(i - 1, 0, k)], cc[cci(ic - 1, 1, k)]);
            ch[chi(i - 1, k, 0)] = x + y;
            let tr2 = x - y;
            let (x, y) = (cc[cci(i, 0, k)], cc[cci(ic, 1, k)]);
            let ti2 = x + y;
            ch[chi(i, k, 0)] = x - y;
            let (a, b) = mulpm(wa[i - 2], wa[i - 1], ti2, tr2);
            ch[chi(i, k, 1)] = a;
            ch[chi(i - 1, k, 1)] = b;
        }
    }
}

fn radb3(l1: usize, ido: usize, wa: &[f64], cc: &[f64], ch: &mut [f64]) {
    const IP: usize = 3;
    const TAUR: f64 = -0.5;
    const TAUI: f64 = 0.866_025_403_784_438_6;
    let cci = |a: usize, b: usize, c: usize| a + ido * (b + IP * c);
    let chi = |a: usize, b: usize, c: usize| a + ido * (b + l1 * c);
    let w = |x: usize, i: usize| wa[i + x * (ido - 1)];
    for k in 0..l1 {
        let tr2 = 2.0 * cc[cci(ido - 1, 1, k)];
        let cr2 = cc[cci(0, 0, k)] + TAUR * tr2;
        ch[chi(0, k, 0)] = cc[cci(0, 0, k)] + tr2;
        let ci3 = 2.0 * TAUI * cc[cci(0, 2, k)];
        ch[chi(0, k, 2)] = cr2 + ci3;
        ch[chi(0, k, 1)] = cr2 - ci3;
    }
    if ido == 1 {
        return;
    }
    for k in 0..l1 {
        let (mut i, mut ic) = (2, ido - 2);
        while i < ido {
            let tr2 = cc[cci(i - 1, 2, k)] + cc[cci(ic - 1, 1, k)];
            let ti2 = cc[cci(i, 2, k)] - cc[cci(ic, 1, k)];
            let cr2 = cc[cci(i - 1, 0, k)] + TAUR * tr2;
            let ci2 = cc[cci(i, 0, k)] + TAUR * ti2;
            ch[chi(i - 1, k, 0)] = cc[cci(i - 1, 0, k)] + tr2;
            ch[chi(i, k, 0)] = cc[cci(i, 0, k)] + ti2;
            let cr3 = TAUI * (cc[cci(i - 1, 2, k)] - cc[cci(ic - 1, 1, k)]);
            let ci3 = TAUI * (cc[cci(i, 2, k)] + cc[cci(ic, 1, k)]);
            let (dr3, dr2) = (cr2 + ci3, cr2 - ci3);
            let (di2, di3) = (ci2 + cr3, ci2 - cr3);
            let (a, b) = mulpm(w(0, i - 2), w(0, i - 1), di2, dr2);
            ch[chi(i, k, 1)] = a;
            ch[chi(i - 1, k, 1)] = b;
            let (a, b) = mulpm(w(1, i - 2), w(1, i - 1), di3, dr3);
            ch[chi(i, k, 2)] = a;
            ch[chi(i - 1, k, 2)] = b;
            i += 2;
            ic = ic.wrapping_sub(2);
        }
    }
}

fn radb4(l1: usize, ido: usize, wa: &[f64], cc: &[f64], ch: &mut [f64]) {
    const IP: usize = 4;
    const SQRT2: f64 = std::f64::consts::SQRT_2;
    let cci = |a: usize, b: usize, c: usize| a + ido * (b + IP * c);
    let chi = |a: usize, b: usize, c: usize| a + ido * (b + l1 * c);
    let w = |x: usize, i: usize| wa[i + x * (ido - 1)];
    for k in 0..l1 {
        let (x, y) = (cc[cci(0, 0, k)], cc[cci(ido - 1, 3, k)]);
        let (tr2, tr1) = (x + y, x - y);
        let tr3 = 2.0 * cc[cci(ido - 1, 1, k)];
        let tr4 = 2.0 * cc[cci(0, 2, k)];
        ch[chi(0, k, 0)] = tr2 + tr3;
        ch[chi(0, k, 2)] = tr2 - tr3;
        ch[chi(0, k, 3)] = tr1 + tr4;
        ch[chi(0, k, 1)] = tr1 - tr4;
    }
    if ido & 1 == 0 {
        for k in 0..l1 {
            let (x, y) = (cc[cci(0, 3, k)], cc[cci(0, 1, k)]);
            let (ti1, ti2) = (x + y, x - y);
            let (x, y) = (cc[cci(ido - 1, 0, k)], cc[cci(ido - 1, 2, k)]);
            let (tr2, tr1) = (x + y, x - y);
            ch[chi(ido - 1, k, 0)] = tr2 + tr2;
            ch[chi(ido - 1, k, 1)] = SQRT2 * (tr1 - ti1);
            ch[chi(ido - 1, k, 2)] = ti2 + ti2;
            ch[chi(ido - 1, k, 3)] = -SQRT2 * (tr1 + ti1);
        }
    }
    if ido <= 2 {
        return;
    }
    for k in 0..l1 {
        for i in (2..ido).step_by(2) {
            let ic = ido - i;
            let (x, y) = (cc[cci(i - 1, 0, k)], cc[cci(ic - 1, 3, k)]);
            let (tr2, tr1) = (x + y, x - y);
            let (x, y) = (cc[cci(i, 0, k)], cc[cci(ic, 3, k)]);
            let (ti1, ti2) = (x + y, x - y);
            let (x, y) = (cc[cci(i, 2, k)], cc[cci(ic, 1, k)]);
            let (tr4, ti3) = (x + y, x - y);
            let (x, y) = (cc[cci(i - 1, 2, k)], cc[cci(ic - 1, 1, k)]);
            let (tr3, ti4) = (x + y, x - y);
            ch[chi(i - 1, k, 0)] = tr2 + tr3;
            let cr3 = tr2 - tr3;
            ch[chi(i, k, 0)] = ti2 + ti3;
            let ci3 = ti2 - ti3;
            let (cr4, cr2) = (tr1 + tr4, tr1 - tr4);
            let (ci2, ci4) = (ti1 + ti4, ti1 - ti4);
            for (x, ci, cr) in [(0, ci2, cr2), (1, ci3, cr3), (2, ci4, cr4)] {
                let (a, b) = mulpm(w(x, i - 2), w(x, i - 1), ci, cr);
                ch[chi(i, k, x + 1)] = a;
                ch[chi(i - 1, k, x + 1)] = b;
            }
        }
    }
}

fn radb5(l1: usize, ido: usize, wa: &[f64], cc: &[f64], ch: &mut [f64]) {
    const IP: usize = 5;
    const TR11: f64 = 0.309_016_994_374_947_45;
    const TI11: f64 = 0.951_056_516_295_153_5;
    const TR12: f64 = -0.809_016_994_374_947_5;
    const TI12: f64 = 0.587_785_252_292_473_1;
    let cci = |a: usize, b: usize, c: usize| a + ido * (b + IP * c);
    let chi = |a: usize, b: usize, c: usize| a + ido * (b + l1 * c);
    let w = |x: usize, i: usize| wa[i + x * (ido - 1)];
    for k in 0..l1 {
        let ti5 = cc[cci(0, 2, k)] + cc[cci(0, 2, k)];
        let ti4 = cc[cci(0, 4, k)] + cc[cci(0, 4, k)];
        let tr2 = cc[cci(ido - 1, 1, k)] + cc[cci(ido - 1, 1, k)];
        let tr3 = cc[cci(ido - 1, 3, k)] + cc[cci(ido - 1, 3, k)];
        let c0 = cc[cci(0, 0, k)];
        ch[chi(0, k, 0)] = c0 + tr2 + tr3;
        let cr2 = c0 + TR11 * tr2 + TR12 * tr3;
        let cr3 = c0 + TR12 * tr2 + TR11 * tr3;
        let (ci5, ci4) = mulpm(ti5, ti4, TI11, TI12);
        ch[chi(0, k, 4)] = cr2 + ci5;
        ch[chi(0, k, 1)] = cr2 - ci5;
        ch[chi(0, k, 3)] = cr3 + ci4;
        ch[chi(0, k, 2)] = cr3 - ci4;
    }
    if ido == 1 {
        return;
    }
    for k in 0..l1 {
        let (mut i, mut ic) = (2, ido - 2);
        while i < ido {
            let (x, y) = (cc[cci(i - 1, 2, k)], cc[cci(ic - 1, 1, k)]);
            let (tr2, tr5) = (x + y, x - y);
            let (x, y) = (cc[cci(i, 2, k)], cc[cci(ic, 1, k)]);
            let (ti5, ti2) = (x + y, x - y);
            let (x, y) = (cc[cci(i - 1, 4, k)], cc[cci(ic - 1, 3, k)]);
            let (tr3, tr4) = (x + y, x - y);
            let (x, y) = (cc[cci(i, 4, k)], cc[cci(ic, 3, k)]);
            let (ti4, ti3) = (x + y, x - y);
            let (c0r, c0i) = (cc[cci(i - 1, 0, k)], cc[cci(i, 0, k)]);
            ch[chi(i - 1, k, 0)] = c0r + tr2 + tr3;
            ch[chi(i, k, 0)] = c0i + ti2 + ti3;
            let cr2 = c0r + TR11 * tr2 + TR12 * tr3;
            let ci2 = c0i + TR11 * ti2 + TR12 * ti3;
            let cr3 = c0r + TR12 * tr2 + TR11 * tr3;
            let ci3 = c0i + TR12 * ti2 + TR11 * ti3;
            let (cr5, cr4) = mulpm(tr5, tr4, TI11, TI12);
            let (ci5, ci4) = mulpm(ti5, ti4, TI11, TI12);
            let (dr4, dr3) = (cr3 + ci4, cr3 - ci4);
            let (di3, di4) = (ci3 + cr4, ci3 - cr4);
            let (dr5, dr2) = (cr2 + ci5, cr2 - ci5);
            let (di2, di5) = (ci2 + cr5, ci2 - cr5);
            for (x, di, dr) in [(0, di2, dr2), (1, di3, dr3), (2, di4, dr4), (3, di5, dr5)] {
                let (a, b) = mulpm(w(x, i - 2), w(x, i - 1), di, dr);
                ch[chi(i, k, x + 1)] = a;
                ch[chi(i - 1, k, x + 1)] = b;
            }
            i += 2;
            ic = ic.wrapping_sub(2);
        }
    }
}

/// The generic pass for an odd prime factor `ip` over 5.
fn radbg(
    l1: usize,
    ido: usize,
    ip: usize,
    wa: &[f64],
    csarr: &[f64],
    cc: &mut [f64],
    ch: &mut [f64],
) {
    let ipph = ip.div_ceil(2);
    let idl1 = ido * l1;
    let cci = |a: usize, b: usize, c: usize| a + ido * (b + ip * c);
    let chi = |a: usize, b: usize, c: usize| a + ido * (b + l1 * c);

    for k in 0..l1 {
        for i in 0..ido {
            ch[chi(i, k, 0)] = cc[cci(i, 0, k)];
        }
    }
    for j in 1..ipph {
        let jc = ip - j;
        let j2 = 2 * j - 1;
        for k in 0..l1 {
            ch[chi(0, k, j)] = 2.0 * cc[cci(ido - 1, j2, k)];
            ch[chi(0, k, jc)] = 2.0 * cc[cci(0, j2 + 1, k)];
        }
    }
    if ido != 1 {
        for j in 1..ipph {
            let jc = ip - j;
            let j2 = 2 * j - 1;
            for k in 0..l1 {
                let (mut i, mut ic) = (1, ido - 3);
                while i <= ido - 2 {
                    let (a, b) = (cc[cci(i, j2 + 1, k)], cc[cci(ic, j2, k)]);
                    ch[chi(i, k, j)] = a + b;
                    ch[chi(i, k, jc)] = a - b;
                    let (a, b) = (cc[cci(i + 1, j2 + 1, k)], cc[cci(ic + 1, j2, k)]);
                    ch[chi(i + 1, k, j)] = a - b;
                    ch[chi(i + 1, k, jc)] = a + b;
                    i += 2;
                    ic = ic.wrapping_sub(2);
                }
            }
        }
    }
    for l in 1..ipph {
        let lc = ip - l;
        for ik in 0..idl1 {
            cc[ik + idl1 * l] =
                ch[ik] + csarr[2 * l] * ch[ik + idl1] + csarr[4 * l] * ch[ik + idl1 * 2];
            cc[ik + idl1 * lc] = csarr[2 * l + 1] * ch[ik + idl1 * (ip - 1)]
                + csarr[4 * l + 1] * ch[ik + idl1 * (ip - 2)];
        }
        let mut iang = 2 * l;
        let mut next = || {
            iang += l;
            if iang > ip {
                iang -= ip;
            }
            (csarr[2 * iang], csarr[2 * iang + 1])
        };
        let (mut j, mut jc) = (3, ip - 3);
        while j + 3 < ipph {
            let (ar1, ai1) = next();
            let (ar2, ai2) = next();
            let (ar3, ai3) = next();
            let (ar4, ai4) = next();
            for ik in 0..idl1 {
                let c = |x: usize| ch[ik + idl1 * x];
                cc[ik + idl1 * l] += ar1 * c(j) + ar2 * c(j + 1) + ar3 * c(j + 2) + ar4 * c(j + 3);
                cc[ik + idl1 * lc] +=
                    ai1 * c(jc) + ai2 * c(jc - 1) + ai3 * c(jc - 2) + ai4 * c(jc - 3);
            }
            j += 4;
            jc -= 4;
        }
        while j + 1 < ipph {
            let (ar1, ai1) = next();
            let (ar2, ai2) = next();
            for ik in 0..idl1 {
                let c = |x: usize| ch[ik + idl1 * x];
                cc[ik + idl1 * l] += ar1 * c(j) + ar2 * c(j + 1);
                cc[ik + idl1 * lc] += ai1 * c(jc) + ai2 * c(jc - 1);
            }
            j += 2;
            jc -= 2;
        }
        while j < ipph {
            let (war, wai) = next();
            for ik in 0..idl1 {
                cc[ik + idl1 * l] += war * ch[ik + idl1 * j];
                cc[ik + idl1 * lc] += wai * ch[ik + idl1 * jc];
            }
            j += 1;
            jc -= 1;
        }
    }
    for j in 1..ipph {
        for ik in 0..idl1 {
            ch[ik] += ch[ik + idl1 * j];
        }
    }
    for j in 1..ipph {
        let jc = ip - j;
        for k in 0..l1 {
            let (a, b) = (cc[chi(0, k, j)], cc[chi(0, k, jc)]);
            ch[chi(0, k, jc)] = a + b;
            ch[chi(0, k, j)] = a - b;
        }
    }
    if ido == 1 {
        return;
    }
    for j in 1..ipph {
        let jc = ip - j;
        for k in 0..l1 {
            for i in (1..ido - 1).step_by(2) {
                let (a, b) = (cc[chi(i, k, j)], cc[chi(i + 1, k, jc)]);
                ch[chi(i, k, j)] = a - b;
                ch[chi(i, k, jc)] = a + b;
                let (a, b) = (cc[chi(i + 1, k, j)], cc[chi(i, k, jc)]);
                ch[chi(i + 1, k, j)] = a + b;
                ch[chi(i + 1, k, jc)] = a - b;
            }
        }
    }
    for j in 1..ip {
        let is = (j - 1) * (ido - 1);
        for k in 0..l1 {
            let mut idij = is;
            for i in (1..ido - 1).step_by(2) {
                let (t1, t2) = (ch[chi(i, k, j)], ch[chi(i + 1, k, j)]);
                ch[chi(i, k, j)] = wa[idij] * t1 - wa[idij + 1] * t2;
                ch[chi(i + 1, k, j)] = wa[idij] * t2 + wa[idij + 1] * t1;
                idij += 2;
            }
        }
    }
}

/// The unnormalized DCT-II of one length, as `scipy.fftpack.dct` computes it.
pub(crate) struct Dct2 {
    n: usize,
    passes: Vec<Pass>,
    twiddle: Vec<f64>,
}

impl Dct2 {
    /// Plans the transform. The caller checks [`is_supported_length`].
    pub(crate) fn new(n: usize) -> Self {
        debug_assert!(is_supported_length(n));
        let roots = UnityRoots::new(n);
        let factors = factorize(n);
        let mut passes = Vec::new();
        if factors.len() == 1 {
            passes.push(Pass::new(1, 1, n, &roots));
        } else if factors.len() > 1 {
            let mut l1 = 1;
            for factor in factors {
                passes.push(Pass::new(l1, n / (factor * l1), factor, &roots));
                l1 *= factor;
            }
        }
        let quarter = UnityRoots::new(4 * n);
        let twiddle = (0..n).map(|i| quarter.get(i + 1).0).collect();
        Self { n, passes, twiddle }
    }

    /// Transforms `data` in place. `scratch` must have the length of `data`.
    pub(crate) fn run(&self, data: &mut [f64], scratch: &mut [f64]) {
        let n = self.n;
        debug_assert_eq!(data.len(), n);
        debug_assert_eq!(scratch.len(), n);
        let ns2 = n.div_ceil(2);
        data[0] *= 2.0;
        if n & 1 == 0 {
            data[n - 1] *= 2.0;
        }
        let mut k = 1;
        while k + 1 < n {
            let t = data[k + 1];
            data[k + 1] = t - data[k];
            data[k] += t;
            k += 2;
        }

        // The backward real FFT, with the passes in order. Each pass reads
        // one buffer and writes the other.
        let mut in_data = true;
        for pass in &self.passes {
            if in_data {
                pass.run(data, scratch);
            } else {
                pass.run(scratch, data);
            }
            in_data = !in_data;
        }
        if !in_data {
            data.copy_from_slice(scratch);
        }
        scratch.copy_from_slice(data);
        let res = &*scratch;

        let tw = &self.twiddle;
        data[0] = res[0];
        let (mut k, mut kc) = (1, n.wrapping_sub(1));
        while k < ns2 {
            let t1 = tw[k - 1] * res[kc] + tw[kc - 1] * res[k];
            let t2 = tw[k - 1] * res[k] - tw[kc - 1] * res[kc];
            data[k] = 0.5 * (t1 + t2);
            data[kc] = 0.5 * (t1 - t2);
            k += 1;
            kc -= 1;
        }
        if n & 1 == 0 {
            data[ns2] = res[ns2] * tw[ns2 - 1];
        }
    }
}

/// A reference DCT-II, for the tests: `2 * sum(x[i] * cos(pi * k * (2i + 1) / 2n))`.
#[cfg(test)]
fn reference(data: &[f64]) -> Vec<f64> {
    use std::f64::consts::PI;

    let n = data.len();
    (0..n)
        .map(|k| {
            2.0 * data
                .iter()
                .enumerate()
                .map(|(i, x)| x * (PI * k as f64 * (2 * i + 1) as f64 / (2 * n) as f64).cos())
                .sum::<f64>()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_the_dct() {
        for n in (1..=MAX_LENGTH)
            .filter(|&n| is_supported_length(n))
            .step_by(7)
        {
            let input: Vec<f64> = (0..n).map(|i| ((i * 37 + 11) % 256) as f64).collect();
            let expected = reference(&input);
            let mut data = input.clone();
            let mut scratch = vec![0.0; n];
            Dct2::new(n).run(&mut data, &mut scratch);
            for (k, (a, b)) in data.iter().zip(&expected).enumerate() {
                assert!(
                    (a - b).abs() < 1e-6 * (n as f64) * 256.0,
                    "n={n} k={k}: {a} vs {b}"
                );
            }
        }
    }

    fn fnv1a(values: &[f64]) -> u64 {
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        for byte in values.iter().flat_map(|value| value.to_le_bytes()) {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
        hash
    }

    /// Compares the results with `scipy.fftpack.dct` of SciPy 1.18.1, for
    /// every supported length. `dct.tsv` holds the FNV-1a hash of the bytes
    /// of the results. `generate.py` in the same directory makes it.
    #[test]
    fn matches_scipy_bit_for_bit() {
        let fixture = include_str!("../../tests/fixtures/imagehash/dct.tsv");
        let mut checked = 0;
        for line in fixture.lines().filter(|line| !line.starts_with('#')) {
            let mut fields = line.split('\t');
            let n: usize = fields.next().unwrap().parse().unwrap();
            let kind = fields.next().unwrap();
            let expected = u64::from_str_radix(fields.next().unwrap(), 16).unwrap();
            assert!(is_supported_length(n), "n={n}");
            let mut data: Vec<f64> = match kind {
                "ramp" => (0..n).map(|i| ((i * 37 + 11) % 256) as f64).collect(),
                _ => vec![7.0; n],
            };
            let mut scratch = vec![0.0; n];
            Dct2::new(n).run(&mut data, &mut scratch);
            assert_eq!(fnv1a(&data), expected, "n={n} {kind}");
            checked += 1;
        }
        let supported = (1..=MAX_LENGTH).filter(|&n| is_supported_length(n)).count();
        assert_eq!(checked, 2 * supported);
    }

    #[test]
    fn gives_exact_zeros_for_constant_input() {
        for n in [8, 32, 64, 128, 256] {
            let mut data = vec![7.0; n];
            let mut scratch = vec![0.0; n];
            Dct2::new(n).run(&mut data, &mut scratch);
            assert_eq!(data[0], 14.0 * n as f64);
            assert!(data[1..].iter().all(|&x| x == 0.0), "n={n}: {data:?}");
        }
    }

    #[test]
    fn accepts_lengths() {
        assert!(is_supported_length(1));
        assert!(is_supported_length(32));
        assert!(is_supported_length(131));
        assert!(!is_supported_length(137));
        assert!(!is_supported_length(274));
        assert!(is_supported_length(1000));
        assert!(!is_supported_length(1001));
        assert!(is_supported_length(1024));
        assert!(!is_supported_length(0));
    }

    #[test]
    fn rounds_the_angle_twice() {
        // Values that ducc0 computes on x86-64 with 80-bit long doubles.
        assert_eq!(unity_angle(1), std::f64::consts::FRAC_PI_4);
        assert_eq!(unity_angle(2), std::f64::consts::FRAC_PI_8);
    }
}
