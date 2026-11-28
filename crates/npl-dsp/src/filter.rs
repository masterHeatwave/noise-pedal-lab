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

/// Outputs of the state-variable filter for one sample.
#[derive(Debug, Clone, Copy, Default)]
pub struct SvfOut {
    pub low: f32,
    pub band: f32,
    pub high: f32,
}

/// TPT state-variable filter (12 dB/octave): lowpass, bandpass and highpass
/// outputs at once, stable under fast cutoff modulation.
/// Reference: A. Simper, "Linear trapezoidal integrated SVF" (Cytomic, 2013).
#[derive(Debug, Clone)]
pub struct Svf {
    ic1: f32,
    ic2: f32,
    a1: f32,
    a2: f32,
    a3: f32,
    k: f32,
    sample_rate: f32,
}

impl Default for Svf {
    fn default() -> Self {
        let mut f = Self {
            ic1: 0.0,
            ic2: 0.0,
            a1: 0.0,
            a2: 0.0,
            a3: 0.0,
            k: 1.0,
            sample_rate: 48_000.0,
        };
        f.set(1_000.0, 0.707);
        f
    }
}

impl Svf {
    pub fn prepare(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        self.reset();
    }

    pub fn reset(&mut self) {
        self.ic1 = 0.0;
        self.ic2 = 0.0;
    }

    /// Set cutoff/centre frequency and resonance (Q > 0; 0.707 = no peak).
    #[inline]
    pub fn set(&mut self, cutoff_hz: f32, q: f32) {
        let fc = cutoff_hz.clamp(1.0, 0.49 * self.sample_rate);
        let g = (PI * fc / self.sample_rate).tan();
        self.k = 1.0 / q.max(0.05);
        self.a1 = 1.0 / (1.0 + g * (g + self.k));
        self.a2 = g * self.a1;
        self.a3 = g * self.a2;
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> SvfOut {
        let v3 = x - self.ic2;
        let v1 = self.a1 * self.ic1 + self.a2 * v3;
        let v2 = self.ic2 + self.a2 * self.ic1 + self.a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        SvfOut {
            low: v2,
            band: v1,
            high: x - self.k * v1 - v2,
        }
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

    #[test]
    fn svf_bandpass_peaks_at_centre() {
        let mut f = Svf::default();
        f.prepare(SR);
        f.set(1_000.0, 2.0);
        let at = sine_gain(|x| f.tick(x).band, 1_000.0);
        let mut f2 = Svf::default();
        f2.prepare(SR);
        f2.set(1_000.0, 2.0);
        let off = sine_gain(|x| f2.tick(x).band, 4_000.0);
        // The band output peaks at the centre frequency.
        assert!(at > off * 3.0, "centre {at} vs off-centre {off}");
    }

    #[test]
    fn svf_lowpass_passes_dc() {
        let mut f = Svf::default();
        f.prepare(SR);
        f.set(500.0, 0.707);
        let mut y = 0.0;
        for _ in 0..10_000 {
            y = f.tick(1.0).low;
        }
        assert!((y - 1.0).abs() < 1e-3);
    }
}
