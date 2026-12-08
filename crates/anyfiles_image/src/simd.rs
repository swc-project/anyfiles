//! Runtime SIMD dispatch built on [`fearless_simd`].
//!
//! On x86 and x86-64 targets with baseline SSE2, [`fearless_simd::dispatch!`]
//! compiles four copies of every loop: SSE2, SSE4.2, AVX2, and AVX-512.
//! Skipping the SSE4.2 specialization falls back to baseline SSE2 on CPUs
//! without AVX2 while keeping full AVX2 and AVX-512 acceleration on modern
//! CPUs, removing the SSE4.2 clones from the native bindings.

/// Dispatches an operation to the best compiled SIMD level for `level`.
///
/// On x86/x86-64 with baseline SSE2, this compiles AVX-512, AVX2, and baseline
/// SSE2 without an intermediate SSE4.2 specialization. On all other targets
/// (AArch64, WebAssembly, etc.), it forwards directly to
/// [`fearless_simd::dispatch!`].
macro_rules! dispatch {
    ($level:expr, $simd:pat => $op:expr) => {{
        #[cfg(all(
            any(target_arch = "x86", target_arch = "x86_64"),
            target_feature = "sse2",
            target_feature = "fxsr"
        ))]
        {
            use ::fearless_simd::Simd as _;
            let level: ::fearless_simd::Level = $level;
            if let Some(avx512) = level.as_avx512() {
                avx512.vectorize(
                    #[inline(always)]
                    || {
                        let $simd = avx512;
                        $op
                    },
                )
            } else if let Some(avx2) = level.as_avx2() {
                avx2.vectorize(
                    #[inline(always)]
                    || {
                        let $simd = avx2;
                        $op
                    },
                )
            } else {
                let sse2 = level
                    .as_sse2()
                    .expect("SSE2 is guaranteed on targets with sse2 and fxsr");
                sse2.vectorize(
                    #[inline(always)]
                    || {
                        let $simd = sse2;
                        $op
                    },
                )
            }
        }
        #[cfg(not(all(
            any(target_arch = "x86", target_arch = "x86_64"),
            target_feature = "sse2",
            target_feature = "fxsr"
        )))]
        {
            ::fearless_simd::dispatch!($level, $simd => $op)
        }
    }};
}

pub(crate) use dispatch;
