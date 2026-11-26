// SPDX-License-Identifier: GPL-3.0-or-later
//! Static waveshaping curves (memoryless nonlinearities).
//!
//! These create harmonics, and therefore aliasing. Phase 2 adds oversampling
//! and antiderivative anti-aliasing (ADAA) around them.

/// Soft clipper: smooth, symmetric, output in (-1, 1). Adds odd harmonics.
#[inline]
pub fn soft_clip(x: f32) -> f32 {
    x.tanh()
}

/// Hard clipper at +/-1. Very bright; aliases heavily without oversampling.
#[inline]
pub fn hard_clip(x: f32) -> f32 {
    x.clamp(-1.0, 1.0)
}

/// Asymmetric soft clipper: the negative half clips harder than the positive,
/// roughly like a mismatched diode pair or a biased transistor stage.
/// Adds even harmonics as well as odd ones. `bias` in 0..1 sets the asymmetry.
#[inline]
pub fn asym_clip(x: f32, bias: f32) -> f32 {
    if x >= 0.0 {
        x.tanh()
    } else {
        (x * (1.0 + 2.0 * bias)).tanh() / (1.0 + bias)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clippers_are_bounded() {
        for i in -1000..=1000 {
            let x = i as f32 * 0.1;
            assert!(soft_clip(x).abs() <= 1.0);
            assert!(hard_clip(x).abs() <= 1.0);
            assert!(asym_clip(x, 0.5).abs() <= 1.0);
        }
    }

    #[test]
    fn soft_clip_is_transparent_for_small_signals() {
        assert!((soft_clip(0.001) - 0.001).abs() < 1e-6);
    }

    #[test]
    fn asym_clip_is_asymmetric() {
        assert!(asym_clip(2.0, 0.5) + asym_clip(-2.0, 0.5) > 0.05);
    }
}
