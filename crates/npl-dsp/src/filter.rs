// SPDX-License-Identifier: GPL-3.0-or-later
//! First-order filters: the digital equivalents of single RC networks.
//!
//! These use the topology-preserving transform (TPT / "zero-delay feedback"),
//! so the cutoff can be swept quickly by knobs or LFOs without instability.
//! Reference: V. Zavalishin, *The Art of VA Filter Design*, ch. 3.

use core::f32::consts::PI;

/// TPT one-pole lowpass (6 dB/octave).
#[derive(Debug, Clone)]
pub struct OnePoleLowpass {
    g: f32,
    s: f32,
    sample_rate: f32,
}

impl Default for OnePoleLowpass {
    fn default() -> Self {
        Self {
            g: 0.0,
            s: 0.0,
            sample_rate: 48_000.0,
        }
    }
}

impl OnePoleLowpass {
    pub fn new(sample_rate: f32, cutoff_hz: f32) -> Self {
        let mut f = Self {
            sample_rate,
            ..Self::default()
        };
        f.set_cutoff(cutoff_hz);
        f
    }

    pub fn prepare(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        self.reset();
    }

    /// Set the -3 dB cutoff frequency, pre-warped for the bilinear transform.
    #[inline]
    pub fn set_cutoff(&mut self, cutoff_hz: f32) {
        let nyquist = 0.5 * self.sample_rate;
        let fc = cutoff_hz.clamp(1.0, nyquist * 0.99);
        let wd = (PI * fc / self.sample_rate).tan();
        self.g = wd / (1.0 + wd);
    }

    pub fn reset(&mut self) {
        self.s = 0.0;
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let v = (x - self.s) * self.g;
        let y = v + self.s;
        self.s = y + v;
        y
    }
}

/// TPT one-pole highpass (6 dB/octave), derived from the lowpass.
#[derive(Debug, Clone, Default)]
pub struct OnePoleHighpass {
    lp: OnePoleLowpass,
}

impl OnePoleHighpass {
    pub fn new(sample_rate: f32, cutoff_hz: f32) -> Self {
        Self {
            lp: OnePoleLowpass::new(sample_rate, cutoff_hz),
        }
    }

    pub fn prepare(&mut self, sample_rate: f32) {
        self.lp.prepare(sample_rate);
    }

    #[inline]
    pub fn set_cutoff(&mut self, cutoff_hz: f32) {
        self.lp.set_cutoff(cutoff_hz);
    }

    pub fn reset(&mut self) {
        self.lp.reset();
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        x - self.lp.tick(x)
    }
}

/// Removes DC offset (e.g. after asymmetric clipping). A highpass at ~10 Hz.
#[derive(Debug, Clone, Default)]
pub struct DcBlocker {
    hp: OnePoleHighpass,
}

impl DcBlocker {
    pub const CUTOFF_HZ: f32 = 10.0;

    pub fn new(sample_rate: f32) -> Self {
        Self {
            hp: OnePoleHighpass::new(sample_rate, Self::CUTOFF_HZ),
        }
    }

    pub fn prepare(&mut self, sample_rate: f32) {
        self.hp.prepare(sample_rate);
        self.hp.set_cutoff(Self::CUTOFF_HZ);
    }

    pub fn reset(&mut self) {
        self.hp.reset();
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        self.hp.tick(x)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    /// RMS gain of a filter for a sine at `freq`, measured after settling.
    fn sine_gain(mut tick: impl FnMut(f32) -> f32, freq: f32) -> f32 {
        let n = (SR as usize) / 2;
        let (mut sum_in, mut sum_out) = (0.0f64, 0.0f64);
        for i in 0..n {
            let x = (2.0 * PI * freq * i as f32 / SR).sin();
            let y = tick(x);
            if i > n / 2 {
                sum_in += (x * x) as f64;
                sum_out += (y * y) as f64;
            }
        }
        (sum_out / sum_in).sqrt() as f32
    }

    #[test]
    fn lowpass_passes_dc_and_cuts_highs() {
        let mut lp = OnePoleLowpass::new(SR, 1_000.0);
        let mut y = 0.0;
        for _ in 0..10_000 {
            y = lp.tick(1.0);
        }
        assert!((y - 1.0).abs() < 1e-4, "DC gain was {y}");

        let mut lp = OnePoleLowpass::new(SR, 1_000.0);
        let g = sine_gain(|x| lp.tick(x), 1_000.0);
        assert!(
            (g - core::f32::consts::FRAC_1_SQRT_2).abs() < 0.02,
            "gain at cutoff was {g}"
        );

        let mut lp = OnePoleLowpass::new(SR, 1_000.0);
        assert!(sine_gain(|x| lp.tick(x), 10_000.0) < 0.15);
    }

    #[test]
    fn highpass_blocks_dc() {
        let mut hp = OnePoleHighpass::new(SR, 100.0);
        let mut y = 1.0;
        for _ in 0..48_000 {
            y = hp.tick(1.0);
        }
        assert!(y.abs() < 1e-4, "DC leaked: {y}");
    }

    #[test]
    fn dc_blocker_keeps_guitar_band() {
        let mut dc = DcBlocker::new(SR);
        let g = sine_gain(|x| dc.tick(x + 0.5), 110.0);
        // Input RMS includes the 0.5 offset; output should be close to the pure sine.
        assert!(g < 1.0);
        let mut dc = DcBlocker::new(SR);
        let g = sine_gain(|x| dc.tick(x), 110.0);
        assert!(g > 0.99, "110 Hz attenuated to {g}");
    }
}
