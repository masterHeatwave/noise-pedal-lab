// SPDX-License-Identifier: GPL-3.0-or-later
//! A big, modulated "space" reverb with optional shimmer (pitch-shifted feedback).
//!
//! Structure:
//!
//! ```text
//! in -> 4 diffusing allpasses -> (+) -> 8-line feedback delay network -> out
//!                                 ^         (Hadamard mixing, per-line damping,
//!                                 |          slow modulation of line lengths)
//!                                 +---- pitch shifter <- tank output  (shimmer)
//! ```
//!
//! Decay is set as T60 (seconds for the tail to fall by 60 dB), up to 15 s and
//! beyond. The shimmer path feeds a pitch-shifted copy of the tail back in, so
//! each pass climbs in pitch ("radiance"). A soft limiter on the tank input
//! keeps very long, shimmering tails bounded.

use crate::delay::{DelayLine, Lfo, Wave};
use crate::pitch::PitchShifter;

const LINES: usize = 8;
/// Feedback-network line lengths in milliseconds (mutually prime-ish).
const LINE_MS: [f32; LINES] = [31.7, 37.9, 43.3, 49.1, 57.7, 64.3, 71.9, 79.3];
/// Input diffuser lengths in milliseconds and gain.
const DIFF_MS: [f32; 4] = [4.77, 3.59, 12.73, 9.31];
const DIFF_GAIN: f32 = 0.7;
/// Line-length modulation depth (ms) and rates (Hz).
const MOD_MS: f32 = 0.9;
/// Level at which each feedback line softly saturates.
const LINE_LIMIT: f32 = 1.5;
/// Tail level around which shimmer feedback is reined in.
const SHIMMER_CEILING: f32 = 0.06;

#[derive(Debug, Clone, Default)]
struct Allpass {
    line: DelayLine,
    len: f32,
}

impl Allpass {
    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        let d = self.line.read(self.len);
        let v = x + DIFF_GAIN * d;
        self.line.write(v);
        d - DIFF_GAIN * v
    }
}

#[derive(Debug, Clone)]
pub struct SpaceReverb {
    sample_rate: f32,
    diffusers: [Allpass; 4],
    lines: [DelayLine; LINES],
    lens: [f32; LINES],
    gains: [f32; LINES],
    damp_state: [f32; LINES],
    damp: f32,
    lfos: [Lfo; 2],
    shimmer: PitchShifter,
    shimmer_gain: f32,
    shimmer_lp: f32,
    last_out: f32,
    t60: f32,
    /// Envelope of the tail, used to rein in the shimmer as the tail grows.
    env: f32,
}

impl Default for SpaceReverb {
    fn default() -> Self {
        let mut r = Self {
            sample_rate: 48_000.0,
            diffusers: Default::default(),
            lines: Default::default(),
            lens: [0.0; LINES],
            gains: [0.0; LINES],
            damp_state: [0.0; LINES],
            damp: 0.25,
            lfos: [Lfo::new(Wave::Sine), Lfo::new(Wave::Triangle)],
            shimmer: PitchShifter::default(),
            shimmer_gain: 0.0,
            shimmer_lp: 0.0,
            last_out: 0.0,
            t60: 3.0,
            env: 0.0,
        };
        r.prepare(48_000.0);
        r
    }
}

impl SpaceReverb {
    /// Allocate buffers for `sample_rate`. May allocate; call from `prepare`.
    pub fn prepare(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        let ms = |m: f32| m * 0.001 * sample_rate;
        for (ap, &m) in self.diffusers.iter_mut().zip(&DIFF_MS) {
            ap.len = ms(m);
            ap.line.allocate(ap.len as usize + 4);
        }
        for ((len, line), &m) in self.lens.iter_mut().zip(&mut self.lines).zip(&LINE_MS) {
            *len = ms(m);
            line.allocate((*len + ms(MOD_MS)) as usize + 8);
        }
        self.lfos[0].prepare(sample_rate);
        self.lfos[0].set_rate(0.13);
        self.lfos[1].prepare(sample_rate);
        self.lfos[1].set_rate(0.21);
        self.shimmer.prepare(sample_rate, 60.0);
        self.set_decay(self.t60);
        self.reset();
    }

    pub fn reset(&mut self) {
        for ap in &mut self.diffusers {
            ap.line.reset();
        }
        for l in &mut self.lines {
            l.reset();
        }
        self.damp_state = [0.0; LINES];
        self.shimmer.reset();
        self.shimmer_lp = 0.0;
        self.last_out = 0.0;
        self.env = 0.0;
        for l in &mut self.lfos {
            l.reset();
        }
    }

    /// Tail length: seconds to decay by 60 dB.
    pub fn set_decay(&mut self, t60: f32) {
        self.t60 = t60.max(0.1);
        for i in 0..LINES {
            self.gains[i] = 10f32.powf(-3.0 * self.lens[i] / (self.sample_rate * self.t60));
        }
    }

    /// High-frequency damping inside the tank: 0 = bright, 0.9 = very dark.
    pub fn set_damping(&mut self, damp: f32) {
        self.damp = damp.clamp(0.0, 0.95);
    }

    /// Shimmer: how much of the pitch-shifted tail is fed back (0..1).
    pub fn set_shimmer(&mut self, amount: f32) {
        self.shimmer_gain = amount.clamp(0.0, 1.0);
    }

    /// Shimmer interval in semitones.
    pub fn set_shimmer_pitch(&mut self, semitones: f32) {
        self.shimmer.set_semitones(semitones);
    }

    /// Process one sample; returns the wet signal only.
    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let mut d = x;
        for ap in &mut self.diffusers {
            d = ap.tick(d);
        }

        // Shimmer: pitch-shift the previous output, darken a little, feed back.
        let shifted = self.shimmer.tick(self.last_out);
        self.shimmer_lp += 0.5 * (shifted - self.shimmer_lp);
        // The shimmer adds energy on every pass, so with long decays it would
        // build up forever. Back it off as the tail gets loud (a gentle
        // compressor on the feedback path) so it blooms but levels out.
        self.env += 0.0005 * (self.last_out.abs() - self.env);
        let tame = 1.0 / (1.0 + (self.env / SHIMMER_CEILING).powi(2));
        let input = d + 0.35 * self.shimmer_gain * tame * self.shimmer_lp;
        // Soft limit what enters the tank so long shimmer tails stay bounded.
        let input = 2.0 * (0.5 * input).tanh();

        let m0 = self.lfos[0].tick();
        let m1 = self.lfos[1].tick();
        let depth = MOD_MS * 0.001 * self.sample_rate;

        let mut taps = [0.0f32; LINES];
        for (i, tap) in taps.iter_mut().enumerate() {
            let m = if i % 2 == 0 { m0 } else { m1 };
            let sign = if i % 3 == 0 { -1.0 } else { 1.0 };
            let raw = self.lines[i].read(self.lens[i] + sign * m * depth * (0.5 + 0.1 * i as f32));
            // Damping (one-pole lowpass) and decay gain per line.
            self.damp_state[i] += (1.0 - self.damp) * (raw - self.damp_state[i]);
            *tap = self.damp_state[i] * self.gains[i];
        }

        // Output: alternate-sign sum of the taps (decorrelated, no comb).
        let out = taps
            .iter()
            .enumerate()
            .map(|(i, &t)| if i % 2 == 0 { t } else { -t })
            .sum::<f32>()
            * 0.35;

        // Mix with a normalised 8x8 Hadamard matrix (fast Walsh-Hadamard).
        hadamard8(&mut taps);
        for (i, t) in taps.iter().enumerate() {
            let inj = if i % 2 == 0 { input } else { -input };
            // Soft-limit each line so endless shimmer feedback saturates instead of growing.
            self.lines[i].write(LINE_LIMIT * ((t + inj * 0.5) / LINE_LIMIT).tanh());
        }

        self.last_out = crate::util::sanitize(out);
        out
    }
}

/// In-place normalised Hadamard transform of 8 values (energy preserving).
#[inline]
fn hadamard8(v: &mut [f32; LINES]) {
    let mut h = 1;
    while h < LINES {
        let mut i = 0;
        while i < LINES {
            for j in i..i + h {
                let (a, b) = (v[j], v[j + h]);
                v[j] = a + b;
                v[j + h] = a - b;
            }
            i += 2 * h;
        }
        h *= 2;
    }
    let norm = 1.0 / (LINES as f32).sqrt();
    for x in v.iter_mut() {
        *x *= norm;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn tail_energy(r: &mut SpaceReverb, from_s: f32, to_s: f32) -> f32 {
        let mut e = 0.0;
        let n = (to_s * SR) as usize;
        for i in 0..n {
            let y = r.tick(if i == 0 { 1.0 } else { 0.0 });
            if i >= (from_s * SR) as usize {
                e += y * y;
            }
        }
        e
    }

    #[test]
    fn longer_decay_means_longer_tail() {
        let mut short = SpaceReverb::default();
        short.set_decay(1.0);
        let mut long = SpaceReverb::default();
        long.set_decay(8.0);
        let es = tail_energy(&mut short, 2.0, 3.0);
        let el = tail_energy(&mut long, 2.0, 3.0);
        assert!(el > es * 100.0, "long {el} vs short {es}");
    }

    #[test]
    fn decay_roughly_matches_t60() {
        let mut r = SpaceReverb::default();
        r.set_decay(2.0);
        let early = tail_energy(&mut r, 0.3, 0.5);
        let mut r = SpaceReverb::default();
        r.set_decay(2.0);
        let late = tail_energy(&mut r, 2.3, 2.5);
        let drop_db = 10.0 * (early / late).log10();
        // 2 s later should be about 60 dB down; allow for damping and modulation.
        assert!((45.0..80.0).contains(&drop_db), "drop {drop_db} dB");
    }

    #[test]
    fn max_shimmer_stays_bounded() {
        let mut r = SpaceReverb::default();
        r.set_decay(15.0);
        r.set_shimmer(1.0);
        r.set_shimmer_pitch(7.0);
        let mut peak = 0.0f32;
        for i in 0..(SR as usize * 20) {
            let x = if i < 48_000 {
                ((i as f32) * 0.05).sin()
            } else {
                0.0
            };
            let y = r.tick(x);
            assert!(y.is_finite());
            peak = peak.max(y.abs());
        }
        assert!(peak < 2.0, "peak {peak}");
    }

    #[test]
    fn hadamard_preserves_energy() {
        let mut v = [1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        hadamard8(&mut v);
        let e: f32 = v.iter().map(|x| x * x).sum();
        assert!((e - 1.0).abs() < 1e-5);
    }
}
