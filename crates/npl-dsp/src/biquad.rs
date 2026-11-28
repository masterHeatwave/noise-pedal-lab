// SPDX-License-Identifier: GPL-3.0-or-later
//! Second-order IIR filters ("biquads") for fixed tone shaping: speaker
//! cabinet curves, shelving and peaking EQ.
//!
//! Coefficients follow R. Bristow-Johnson's "Audio EQ Cookbook". The filter
//! runs in transposed direct form II, which is well behaved in `f32` for the
//! slowly-changing settings these are used for. For fast cutoff sweeps use
//! [`crate::Svf`] instead.

use core::f32::consts::PI;

/// A second-order IIR section.
#[derive(Debug, Clone, Copy)]
pub struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Default for Biquad {
    /// A pass-through filter.
    fn default() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            z1: 0.0,
            z2: 0.0,
        }
    }
}

/// Shared cookbook intermediates: (cos w0, alpha).
fn w0_alpha(sample_rate: f32, freq: f32, q: f32) -> (f32, f32) {
    let f = freq.clamp(1.0, 0.49 * sample_rate);
    let w0 = 2.0 * PI * f / sample_rate;
    (w0.cos(), w0.sin() / (2.0 * q.max(0.05)))
}

impl Biquad {
    fn from_raw(b0: f32, b1: f32, b2: f32, a0: f32, a1: f32, a2: f32) -> Self {
        let inv = 1.0 / a0;
        Self {
            b0: b0 * inv,
            b1: b1 * inv,
            b2: b2 * inv,
            a1: a1 * inv,
            a2: a2 * inv,
            z1: 0.0,
            z2: 0.0,
        }
    }

    /// Keep the state, take another filter's coefficients (click-free retune).
    pub fn set_coeffs_from(&mut self, other: &Biquad) {
        self.b0 = other.b0;
        self.b1 = other.b1;
        self.b2 = other.b2;
        self.a1 = other.a1;
        self.a2 = other.a2;
    }

    pub fn lowpass(sample_rate: f32, freq: f32, q: f32) -> Self {
        let (c, a) = w0_alpha(sample_rate, freq, q);
        Self::from_raw(
            (1.0 - c) / 2.0,
            1.0 - c,
            (1.0 - c) / 2.0,
            1.0 + a,
            -2.0 * c,
            1.0 - a,
        )
    }

    pub fn highpass(sample_rate: f32, freq: f32, q: f32) -> Self {
        let (c, a) = w0_alpha(sample_rate, freq, q);
        Self::from_raw(
            (1.0 + c) / 2.0,
            -(1.0 + c),
            (1.0 + c) / 2.0,
            1.0 + a,
            -2.0 * c,
            1.0 - a,
        )
    }

    /// Bell (peaking) EQ: `gain_db` at `freq`, width set by `q`.
    pub fn peaking(sample_rate: f32, freq: f32, q: f32, gain_db: f32) -> Self {
        let (c, a) = w0_alpha(sample_rate, freq, q);
        let g = 10f32.powf(gain_db / 40.0);
        Self::from_raw(
            1.0 + a * g,
            -2.0 * c,
            1.0 - a * g,
            1.0 + a / g,
            -2.0 * c,
            1.0 - a / g,
        )
    }

    /// Low shelf: `gain_db` below `freq` (shelf slope 1).
    pub fn low_shelf(sample_rate: f32, freq: f32, gain_db: f32) -> Self {
        let (c, _) = w0_alpha(sample_rate, freq, 0.707);
        let g = 10f32.powf(gain_db / 40.0);
        let s = (2.0 * PI * freq.clamp(1.0, 0.49 * sample_rate) / sample_rate).sin();
        let a = s / 2.0 * 2f32.sqrt();
        let sq = 2.0 * g.sqrt() * a;
        Self::from_raw(
            g * ((g + 1.0) - (g - 1.0) * c + sq),
            2.0 * g * ((g - 1.0) - (g + 1.0) * c),
            g * ((g + 1.0) - (g - 1.0) * c - sq),
            (g + 1.0) + (g - 1.0) * c + sq,
            -2.0 * ((g - 1.0) + (g + 1.0) * c),
            (g + 1.0) + (g - 1.0) * c - sq,
        )
    }

    /// High shelf: `gain_db` above `freq` (shelf slope 1).
    pub fn high_shelf(sample_rate: f32, freq: f32, gain_db: f32) -> Self {
        let (c, _) = w0_alpha(sample_rate, freq, 0.707);
        let g = 10f32.powf(gain_db / 40.0);
        let s = (2.0 * PI * freq.clamp(1.0, 0.49 * sample_rate) / sample_rate).sin();
        let a = s / 2.0 * 2f32.sqrt();
        let sq = 2.0 * g.sqrt() * a;
        Self::from_raw(
            g * ((g + 1.0) + (g - 1.0) * c + sq),
            -2.0 * g * ((g - 1.0) + (g + 1.0) * c),
            g * ((g + 1.0) + (g - 1.0) * c - sq),
            (g + 1.0) - (g - 1.0) * c + sq,
            2.0 * ((g - 1.0) - (g + 1.0) * c),
            (g + 1.0) - (g - 1.0) * c - sq,
        )
    }

    pub fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }

    /// Magnitude response at `freq` (for tests and plots).
    pub fn magnitude(&self, sample_rate: f32, freq: f32) -> f32 {
        let w = 2.0 * PI * freq / sample_rate;
        let (c1, s1) = (w.cos(), w.sin());
        let (c2, s2) = ((2.0 * w).cos(), (2.0 * w).sin());
        let nr = self.b0 + self.b1 * c1 + self.b2 * c2;
        let ni = -(self.b1 * s1 + self.b2 * s2);
        let dr = 1.0 + self.a1 * c1 + self.a2 * c2;
        let di = -(self.a1 * s1 + self.a2 * s2);
        ((nr * nr + ni * ni) / (dr * dr + di * di)).sqrt()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;
    fn db(x: f32) -> f32 {
        20.0 * x.log10()
    }

    #[test]
    fn lowpass_and_highpass_cut_where_expected() {
        let lp = Biquad::lowpass(SR, 1_000.0, 0.707);
        assert!(db(lp.magnitude(SR, 100.0)).abs() < 0.1);
        assert!((db(lp.magnitude(SR, 1_000.0)) + 3.0).abs() < 0.2);
        assert!(db(lp.magnitude(SR, 10_000.0)) < -38.0);
        let hp = Biquad::highpass(SR, 1_000.0, 0.707);
        assert!(db(hp.magnitude(SR, 10_000.0)).abs() < 0.1);
        assert!(db(hp.magnitude(SR, 100.0)) < -38.0);
    }

    #[test]
    fn peaking_and_shelves_hit_their_gain() {
        let pk = Biquad::peaking(SR, 2_000.0, 1.0, 6.0);
        assert!((db(pk.magnitude(SR, 2_000.0)) - 6.0).abs() < 0.05);
        assert!(db(pk.magnitude(SR, 50.0)).abs() < 0.1);
        let ls = Biquad::low_shelf(SR, 200.0, -6.0);
        assert!((db(ls.magnitude(SR, 20.0)) + 6.0).abs() < 0.2);
        assert!(db(ls.magnitude(SR, 5_000.0)).abs() < 0.2);
        let hs = Biquad::high_shelf(SR, 3_000.0, 4.0);
        assert!((db(hs.magnitude(SR, 18_000.0)) - 4.0).abs() < 0.3);
        assert!(db(hs.magnitude(SR, 100.0)).abs() < 0.1);
    }

    #[test]
    fn tick_matches_magnitude() {
        let mut f = Biquad::peaking(SR, 1_000.0, 2.0, 9.0);
        let mut peak = 0.0f32;
        for i in 0..48_000 {
            let y = f.tick((2.0 * PI * 1_000.0 * i as f32 / SR).sin());
            if i > 24_000 {
                peak = peak.max(y.abs());
            }
        }
        assert!((db(peak) - 9.0).abs() < 0.1, "peak {}", db(peak));
    }
}
