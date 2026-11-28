// SPDX-License-Identifier: GPL-3.0-or-later
//! The passive treble / middle / bass tone stack used in classic American
//! tube amps (the "TMB" stack), modelled from its component values.
//!
//! The analog transfer function is the closed form derived by D. T. Yeh and
//! J. O. Smith, "Discretization of the '59 Fender Bassman Tone Stack"
//! (DAFx 2006). It is a third-order filter whose coefficients depend on the
//! three pot positions; we discretize it with the bilinear transform and run
//! it in `f64` (the coefficients span many orders of magnitude).
//!
//! Like the real circuit the stack is lossy: around -15..-25 dB with the
//! knobs in their usual places, which the amp model makes up afterwards.

/// Component values of a tone stack (ohms and farads).
#[derive(Debug, Clone, Copy)]
pub struct ToneStackParts {
    /// Treble pot.
    pub r1: f64,
    /// Bass pot.
    pub r2: f64,
    /// Middle pot (or the fixed mid resistor on amps without a mid knob).
    pub r3: f64,
    /// Slope resistor.
    pub r4: f64,
    /// Treble cap.
    pub c1: f64,
    /// Bass cap.
    pub c2: f64,
    /// Middle cap.
    pub c3: f64,
}

impl ToneStackParts {
    /// Mid-sixties black-panel American combo (250k treble, 1M bass,
    /// 10k mid, 100k slope, 250 pF / 100 nF / 47 nF).
    pub const BLACK_PANEL: Self = Self {
        r1: 250e3,
        r2: 1e6,
        r3: 10e3,
        r4: 100e3,
        c1: 250e-12,
        c2: 100e-9,
        c3: 47e-9,
    };
}

/// The tone stack as a digital filter.
#[derive(Debug, Clone)]
pub struct ToneStack {
    parts: ToneStackParts,
    sample_rate: f64,
    b: [f64; 4],
    a: [f64; 4],
    x: [f64; 3],
    y: [f64; 3],
}

impl ToneStack {
    pub fn new(parts: ToneStackParts) -> Self {
        let mut t = Self {
            parts,
            sample_rate: 48_000.0,
            b: [1.0, 0.0, 0.0, 0.0],
            a: [1.0, 0.0, 0.0, 0.0],
            x: [0.0; 3],
            y: [0.0; 3],
        };
        t.set(0.5, 0.5, 0.5);
        t
    }

    pub fn prepare(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate as f64;
        self.reset();
    }

    pub fn reset(&mut self) {
        self.x = [0.0; 3];
        self.y = [0.0; 3];
    }

    /// Analog coefficients (b1..b3, a0..a3; b0 = 0) for pot positions
    /// `t`, `m`, `l` in 0..1 (bass already mapped to its taper).
    fn analog(&self, t: f64, m: f64, l: f64) -> ([f64; 4], [f64; 4]) {
        let ToneStackParts {
            r1,
            r2,
            r3,
            r4,
            c1,
            c2,
            c3,
        } = self.parts;
        let b1 = t * c1 * r1 + m * c3 * r3 + l * (c1 * r2 + c2 * r2) + (c1 * r3 + c2 * r3);
        let b2 = t * (c1 * c2 * r1 * r4 + c1 * c3 * r1 * r4)
            - m * m * (c1 * c3 * r3 * r3 + c2 * c3 * r3 * r3)
            + m * (c1 * c3 * r1 * r3 + c1 * c3 * r3 * r3 + c2 * c3 * r3 * r3)
            + l * (c1 * c2 * r1 * r2 + c1 * c2 * r2 * r4 + c1 * c3 * r2 * r4)
            + l * m * (c1 * c3 * r2 * r3 + c2 * c3 * r2 * r3)
            + (c1 * c2 * r1 * r3 + c1 * c2 * r3 * r4 + c1 * c3 * r3 * r4);
        let ccc = c1 * c2 * c3;
        let b3 = l * m * (ccc * r1 * r2 * r3 + ccc * r2 * r3 * r4)
            - m * m * (ccc * r1 * r3 * r3 + ccc * r3 * r3 * r4)
            + m * (ccc * r1 * r3 * r3 + ccc * r3 * r3 * r4)
            + t * ccc * r1 * r3 * r4
            - t * m * ccc * r1 * r3 * r4
            + t * l * ccc * r1 * r2 * r4;
        let a0 = 1.0;
        let a1 = (c1 * r1 + c1 * r3 + c2 * r3 + c2 * r4 + c3 * r4)
            + m * c3 * r3
            + l * (c1 * r2 + c2 * r2);
        let a2 = m
            * (c1 * c3 * r1 * r3 - c2 * c3 * r3 * r4 + c1 * c3 * r3 * r3 + c2 * c3 * r3 * r3)
            + l * m * (c1 * c3 * r2 * r3 + c2 * c3 * r2 * r3)
            - m * m * (c1 * c3 * r3 * r3 + c2 * c3 * r3 * r3)
            + l * (c1 * c2 * r2 * r4 + c1 * c2 * r1 * r2 + c1 * c3 * r2 * r4 + c2 * c3 * r2 * r4)
            + (c1 * c2 * r1 * r4
                + c1 * c3 * r1 * r4
                + c1 * c2 * r3 * r4
                + c1 * c2 * r1 * r3
                + c1 * c3 * r3 * r4
                + c2 * c3 * r3 * r4);
        let a3 = l * m * (ccc * r1 * r2 * r3 + ccc * r2 * r3 * r4)
            - m * m * (ccc * r1 * r3 * r3 + ccc * r3 * r3 * r4)
            + m * (ccc * r3 * r3 * r4 + ccc * r1 * r3 * r3 - ccc * r1 * r3 * r4)
            + l * ccc * r1 * r2 * r4
            + ccc * r1 * r3 * r4;
        ([0.0, b1, b2, b3], [a0, a1, a2, a3])
    }

    /// Map a 0..1 knob to the bass pot's audio (logarithmic) taper.
    fn bass_taper(x: f64) -> f64 {
        // 10% at mid-rotation, like an "A" taper pot.
        let x = x.clamp(0.0, 1.0);
        (10f64.powf(2.0 * x) - 1.0) / 99.0
    }

    /// Set the knobs (each 0..1, as on the amp's 1..10 dials).
    pub fn set(&mut self, treble: f32, middle: f32, bass: f32) {
        let t = (treble as f64).clamp(0.0, 1.0);
        let m = (middle as f64).clamp(0.0, 1.0);
        let l = Self::bass_taper(bass as f64);
        let (bs, as_) = self.analog(t, m, l);
        let c = 2.0 * self.sample_rate;
        let (c2, c3) = (c * c, c * c * c);
        let (b1, b2, b3) = (bs[1] * c, bs[2] * c2, bs[3] * c3);
        let (a0, a1, a2, a3) = (as_[0], as_[1] * c, as_[2] * c2, as_[3] * c3);
        let bd = [
            -b1 - b2 - b3,
            -b1 + b2 + 3.0 * b3,
            b1 + b2 - 3.0 * b3,
            b1 - b2 + b3,
        ];
        let ad = [
            -a0 - a1 - a2 - a3,
            -3.0 * a0 - a1 + a2 + 3.0 * a3,
            -3.0 * a0 + a1 + a2 - 3.0 * a3,
            -a0 + a1 - a2 + a3,
        ];
        let inv = 1.0 / ad[0];
        for i in 0..4 {
            self.b[i] = bd[i] * inv;
            self.a[i] = ad[i] * inv;
        }
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let x = x as f64;
        let [b0, b1, b2, b3] = self.b;
        let [_, a1, a2, a3] = self.a;
        let y = b0 * x + b1 * self.x[0] + b2 * self.x[1] + b3 * self.x[2]
            - a1 * self.y[0]
            - a2 * self.y[1]
            - a3 * self.y[2];
        let y = if y.is_finite() { y } else { 0.0 };
        self.x = [x, self.x[0], self.x[1]];
        self.y = [y, self.y[0], self.y[1]];
        y as f32
    }

    /// Digital magnitude response at `freq` (for tests and plots).
    pub fn magnitude(&self, freq: f32) -> f32 {
        let w = 2.0 * core::f64::consts::PI * freq as f64 / self.sample_rate;
        let eval = |c: &[f64; 4]| {
            let (mut re, mut im) = (0.0, 0.0);
            for (k, v) in c.iter().enumerate() {
                re += v * (k as f64 * w).cos();
                im -= v * (k as f64 * w).sin();
            }
            (re, im)
        };
        let (nr, ni) = eval(&self.b);
        let (dr, di) = eval(&self.a);
        ((nr * nr + ni * ni) / (dr * dr + di * di)).sqrt() as f32
    }

    /// Analog magnitude response at `freq` for the given knobs (reference for tests).
    pub fn analog_magnitude(&self, treble: f32, middle: f32, bass: f32, freq: f32) -> f32 {
        let (b, a) = self.analog(treble as f64, middle as f64, Self::bass_taper(bass as f64));
        let w = 2.0 * core::f64::consts::PI * freq as f64;
        // Powers of jw: 1, jw, -w^2, -jw^3.
        let eval = |c: &[f64; 4]| (c[0] - c[2] * w * w, c[1] * w - c[3] * w * w * w);
        let (nr, ni) = eval(&b);
        let (dr, di) = eval(&a);
        ((nr * nr + ni * ni) / (dr * dr + di * di)).sqrt() as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db(x: f32) -> f32 {
        20.0 * x.log10()
    }

    #[test]
    fn digital_matches_analog_below_a_few_khz() {
        let mut ts = ToneStack::new(ToneStackParts::BLACK_PANEL);
        ts.prepare(96_000.0);
        for &(t, m, b) in &[
            (0.5, 0.5, 0.5),
            (0.8, 0.2, 0.6),
            (0.2, 1.0, 0.1),
            (1.0, 0.0, 1.0),
        ] {
            ts.set(t, m, b);
            for f in [50.0, 120.0, 400.0, 1_000.0, 3_000.0] {
                let d = db(ts.magnitude(f));
                let a = db(ts.analog_magnitude(t, m, b, f));
                assert!(
                    (d - a).abs() < 0.5,
                    "t{t} m{m} b{b} at {f} Hz: digital {d:.2} dB, analog {a:.2} dB"
                );
            }
        }
    }

    #[test]
    fn knobs_do_what_they_say() {
        let mut ts = ToneStack::new(ToneStackParts::BLACK_PANEL);
        ts.prepare(48_000.0);
        ts.set(0.5, 0.5, 0.0);
        let low_bass = ts.magnitude(80.0);
        ts.set(0.5, 0.5, 1.0);
        assert!(db(ts.magnitude(80.0) / low_bass) > 10.0, "bass knob");
        ts.set(0.0, 0.5, 0.5);
        let low_treble = ts.magnitude(5_000.0);
        ts.set(1.0, 0.5, 0.5);
        assert!(db(ts.magnitude(5_000.0) / low_treble) > 6.0, "treble knob");
        ts.set(0.5, 0.0, 0.5);
        let low_mid = ts.magnitude(500.0);
        ts.set(0.5, 1.0, 0.5);
        assert!(db(ts.magnitude(500.0) / low_mid) > 3.0, "middle knob");
        // The classic mid scoop exists with everything at noon.
        ts.set(0.5, 0.5, 0.5);
        assert!(
            ts.magnitude(500.0) < ts.magnitude(80.0) && ts.magnitude(500.0) < ts.magnitude(4_000.0)
        );
    }

    #[test]
    fn stays_finite_and_stable() {
        let mut ts = ToneStack::new(ToneStackParts::BLACK_PANEL);
        ts.prepare(44_100.0);
        ts.set(1.0, 1.0, 1.0);
        let mut y = 0.0;
        for i in 0..100_000 {
            y = ts.tick(if i == 0 { 1.0 } else { 0.0 });
        }
        assert!(y.abs() < 1e-6);
    }
}
