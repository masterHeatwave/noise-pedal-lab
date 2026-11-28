// SPDX-License-Identifier: GPL-3.0-or-later
//! A simple real-time pitch shifter (two crossfading delay taps).
//!
//! The classic "rotating tape head" design: two read heads sweep through a
//! short delay buffer at a speed set by the pitch ratio, half a window apart,
//! each faded in and out with a raised-cosine window so the jumps are hidden.
//! Grainy and a little warbly, which suits shimmer reverbs and lo-fi effects.

use crate::delay::DelayLine;
use core::f32::consts::PI;

#[derive(Debug, Clone, Default)]
pub struct PitchShifter {
    line: DelayLine,
    window: f32,
    phase: f32,
    ratio: f32,
}

impl PitchShifter {
    /// Allocate for a grain window of `window_ms`.
    pub fn prepare(&mut self, sample_rate: f32, window_ms: f32) {
        self.window = (window_ms * 0.001 * sample_rate).max(64.0);
        self.line.allocate(self.window as usize + 8);
        self.phase = 0.0;
        if self.ratio == 0.0 {
            self.ratio = 1.0;
        }
    }

    pub fn reset(&mut self) {
        self.line.reset();
        self.phase = 0.0;
    }

    /// Pitch shift in semitones (e.g. 7.0 = a fifth up, 12.0 = an octave).
    #[inline]
    pub fn set_semitones(&mut self, st: f32) {
        self.ratio = 2f32.powf(st / 12.0);
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        self.line.write(x);
        // The delay shrinks by (ratio - 1) samples per sample for upward shifts.
        self.phase -= (self.ratio - 1.0) / self.window;
        self.phase -= self.phase.floor(); // wrap to 0..1
        let p2 = (self.phase + 0.5).fract();
        let tap = |p: f32| {
            let gain = (PI * p).sin().powi(2);
            gain * self.line.read(2.0 + p * (self.window - 4.0))
        };
        tap(self.phase) + tap(p2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::f32::consts::TAU;

    /// Estimate frequency by counting rising zero crossings.
    fn freq(x: &[f32], sr: f32) -> f32 {
        let crossings = x.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        crossings as f32 * sr / x.len() as f32
    }

    #[test]
    fn shifts_up_a_fifth() {
        let sr = 48_000.0;
        let mut p = PitchShifter::default();
        p.prepare(sr, 40.0);
        p.set_semitones(7.0);
        let y: Vec<f32> = (0..48_000)
            .map(|i| p.tick((TAU * 220.0 * i as f32 / sr).sin()))
            .collect();
        let f = freq(&y[4_800..], sr);
        assert!((f - 329.6).abs() < 12.0, "got {f} Hz, expected ~330");
    }

    #[test]
    fn zero_shift_keeps_pitch_and_level() {
        let sr = 48_000.0;
        let mut p = PitchShifter::default();
        p.prepare(sr, 40.0);
        p.set_semitones(0.0);
        let y: Vec<f32> = (0..24_000)
            .map(|i| p.tick((TAU * 440.0 * i as f32 / sr).sin()))
            .collect();
        assert!((freq(&y[4_800..], sr) - 440.0).abs() < 5.0);
        let peak = y[4_800..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.8 && peak < 1.2, "peak {peak}");
    }
}
