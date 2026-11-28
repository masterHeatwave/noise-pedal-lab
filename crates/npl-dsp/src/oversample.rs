// SPDX-License-Identifier: GPL-3.0-or-later
//! 2x oversampling for nonlinear stages.
//!
//! Clipping creates harmonics above Nyquist that fold back as inharmonic
//! aliasing. Running the clipper at twice the sample rate, with a steep
//! lowpass before and after, removes most of that.
//!
//! Implementation: zero-stuffing + a linear-phase windowed-sinc halfband FIR
//! for interpolation, and the same FIR before decimation. Allocation-free.
//! Latency: `LATENCY` samples at the base rate.

use core::f32::consts::PI;

/// FIR length (odd). 31 taps gives ~70 dB stopband with a Blackman window.
const TAPS: usize = 31;

/// Group delay of up- plus down-sampling, in base-rate samples.
pub const LATENCY: usize = TAPS / 2;

/// A 2x oversampler. Call [`Oversampler2x::process`] once per base-rate sample.
#[derive(Debug, Clone)]
pub struct Oversampler2x {
    coeffs: [f32; TAPS],
    /// Interpolation history (doubled so reads are contiguous).
    up: [f32; 2 * TAPS],
    up_pos: usize,
    /// Decimation history.
    down: [f32; 2 * TAPS],
    down_pos: usize,
}

impl Default for Oversampler2x {
    fn default() -> Self {
        Self::new()
    }
}

impl Oversampler2x {
    pub fn new() -> Self {
        // Halfband lowpass: cutoff at a quarter of the oversampled rate
        // (= the base-rate Nyquist frequency), Blackman window.
        let mut coeffs = [0.0f32; TAPS];
        let mid = (TAPS / 2) as f32;
        let mut sum = 0.0;
        for (n, c) in coeffs.iter_mut().enumerate() {
            let t = n as f32 - mid;
            let sinc = if t == 0.0 {
                0.5
            } else {
                (0.5 * PI * t).sin() / (PI * t)
            };
            let w = 0.42 - 0.5 * (2.0 * PI * n as f32 / (TAPS - 1) as f32).cos()
                + 0.08 * (4.0 * PI * n as f32 / (TAPS - 1) as f32).cos();
            *c = sinc * w;
            sum += *c;
        }
        for c in &mut coeffs {
            *c /= sum; // unity DC gain
        }
        Self {
            coeffs,
            up: [0.0; 2 * TAPS],
            up_pos: 0,
            down: [0.0; 2 * TAPS],
            down_pos: 0,
        }
    }

    pub fn reset(&mut self) {
        self.up = [0.0; 2 * TAPS];
        self.down = [0.0; 2 * TAPS];
        self.up_pos = 0;
        self.down_pos = 0;
    }

    #[inline]
    fn push(buf: &mut [f32; 2 * TAPS], pos: &mut usize, x: f32) {
        *pos = if *pos == 0 { TAPS - 1 } else { *pos - 1 };
        buf[*pos] = x;
        buf[*pos + TAPS] = x;
    }

    #[inline]
    fn convolve(coeffs: &[f32; TAPS], buf: &[f32; 2 * TAPS], pos: usize) -> f32 {
        coeffs
            .iter()
            .zip(&buf[pos..pos + TAPS])
            .map(|(c, x)| c * x)
            .sum()
    }

    /// Run `f` at twice the sample rate on one base-rate input sample.
    #[inline]
    pub fn process(&mut self, x: f32, mut f: impl FnMut(f32) -> f32) -> f32 {
        // Zero-stuff (x2 gain compensates for the inserted zero), interpolate.
        Self::push(&mut self.up, &mut self.up_pos, 2.0 * x);
        let a = Self::convolve(&self.coeffs, &self.up, self.up_pos);
        Self::push(&mut self.up, &mut self.up_pos, 0.0);
        let b = Self::convolve(&self.coeffs, &self.up, self.up_pos);

        // Nonlinearity at 2x, then lowpass and keep every second sample.
        Self::push(&mut self.down, &mut self.down_pos, f(a));
        Self::push(&mut self.down, &mut self.down_pos, f(b));
        Self::convolve(&self.coeffs, &self.down, self.down_pos)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    #[test]
    fn identity_preserves_passband() {
        let mut os = Oversampler2x::new();
        let out: Vec<f32> = (0..9_600)
            .map(|i| os.process((2.0 * PI * 1_000.0 * i as f32 / SR).sin(), |s| s))
            .collect();
        let g = rms(&out[4_800..]) / core::f32::consts::FRAC_1_SQRT_2;
        assert!((g - 1.0).abs() < 0.02, "1 kHz gain {g}");
    }

    #[test]
    fn identity_is_delayed_by_latency() {
        let mut os = Oversampler2x::new();
        let out: Vec<f32> = (0..64)
            .map(|i| os.process(if i == 0 { 1.0 } else { 0.0 }, |s| s))
            .collect();
        let peak = out
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
            .unwrap()
            .0;
        assert_eq!(peak, LATENCY);
    }

    /// Saturate a 7 kHz sine and measure the energy at 13 kHz, where the
    /// 5th harmonic (35 kHz) folds back at 48 kHz unless it was filtered out.
    fn alias_at_13k(oversample: bool) -> f32 {
        let f0 = 7_000.0;
        let mut os = Oversampler2x::new();
        let shape = |s: f32| (4.0 * s).tanh();
        let (mut re, mut im) = (0.0f32, 0.0f32);
        for i in 0..12_000 {
            let x = (2.0 * PI * f0 * i as f32 / SR).sin();
            let y = if oversample {
                os.process(x, shape)
            } else {
                shape(x)
            };
            if i >= 2_000 {
                let ph = 2.0 * PI * 13_000.0 * i as f32 / SR;
                re += y * ph.cos();
                im += y * ph.sin();
            }
        }
        (re * re + im * im).sqrt()
    }

    #[test]
    fn oversampling_reduces_aliasing() {
        let plain = alias_at_13k(false);
        let over = alias_at_13k(true);
        assert!(
            over < plain * 0.05,
            "aliasing not reduced enough: {over} vs {plain}"
        );
    }
}
