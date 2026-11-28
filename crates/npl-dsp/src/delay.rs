// SPDX-License-Identifier: GPL-3.0-or-later
//! Delay lines and low-frequency oscillators.

use core::f32::consts::TAU;

/// A circular delay line with fractional (cubic) reads.
///
/// Memory is allocated by [`DelayLine::allocate`] (call it from `prepare`);
/// `write` and `read` never allocate.
#[derive(Debug, Clone, Default)]
pub struct DelayLine {
    buf: Vec<f32>,
    mask: usize,
    write: usize,
}

impl DelayLine {
    /// Allocate room for at least `max_delay` samples (rounded up to a power of two).
    pub fn allocate(&mut self, max_delay: usize) {
        let size = (max_delay + 4).next_power_of_two();
        self.buf = vec![0.0; size];
        self.mask = size - 1;
        self.write = 0;
    }

    /// Longest usable delay in samples.
    pub fn capacity(&self) -> usize {
        self.buf.len().saturating_sub(4)
    }

    pub fn reset(&mut self) {
        self.buf.fill(0.0);
        self.write = 0;
    }

    /// Push one sample.
    #[inline]
    pub fn write(&mut self, x: f32) {
        if self.buf.is_empty() {
            return;
        }
        self.buf[self.write] = x;
        self.write = (self.write + 1) & self.mask;
    }

    /// Read the sample written `delay` samples ago (fractional, >= 1).
    /// Uses 4-point Hermite interpolation.
    #[inline]
    pub fn read(&self, delay: f32) -> f32 {
        if self.buf.is_empty() {
            return 0.0;
        }
        let d = delay.clamp(1.0, self.capacity() as f32);
        let di = d as usize;
        let f = d - di as f32;
        let at = |k: usize| self.buf[(self.write + self.buf.len() - k) & self.mask];
        // Newest to oldest: x0 = di-1 ago, x1 = di, x2 = di+1, x3 = di+2.
        // (At delays below 2 there is no newer sample yet; reuse x1.)
        let x0 = if di > 1 { at(di - 1) } else { at(di) };
        let (x1, x2, x3) = (at(di), at(di + 1), at(di + 2));
        let c1 = 0.5 * (x2 - x0);
        let c2 = x0 - 2.5 * x1 + 2.0 * x2 - 0.5 * x3;
        let c3 = 0.5 * (x3 - x0) + 1.5 * (x1 - x2);
        ((c3 * f + c2) * f + c1) * f + x1
    }
}

/// LFO waveform.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wave {
    Sine,
    Triangle,
}

/// A low-frequency oscillator with output in -1..1.
#[derive(Debug, Clone)]
pub struct Lfo {
    phase: f32,
    inc: f32,
    wave: Wave,
    sample_rate: f32,
}

impl Lfo {
    pub fn new(wave: Wave) -> Self {
        Self {
            phase: 0.0,
            inc: 0.0,
            wave,
            sample_rate: 48_000.0,
        }
    }

    pub fn prepare(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
    }

    pub fn reset(&mut self) {
        self.phase = 0.0;
    }

    #[inline]
    pub fn set_rate(&mut self, hz: f32) {
        self.inc = hz.max(0.0) / self.sample_rate;
    }

    #[inline]
    pub fn tick(&mut self) -> f32 {
        let p = self.phase;
        self.phase += self.inc;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        match self.wave {
            Wave::Sine => (TAU * p).sin(),
            Wave::Triangle => 1.0 - 4.0 * (p - 0.5).abs(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integer_delay_is_exact() {
        let mut d = DelayLine::default();
        d.allocate(100);
        for i in 0..50 {
            d.write(i as f32);
        }
        // last written = 49 (1 sample ago)
        assert!((d.read(1.0) - 49.0).abs() < 1e-5);
        assert!((d.read(10.0) - 40.0).abs() < 1e-5);
    }

    #[test]
    fn fractional_delay_interpolates() {
        let mut d = DelayLine::default();
        d.allocate(100);
        for i in 0..50 {
            d.write(i as f32); // a ramp: interpolation should be exact
        }
        assert!((d.read(10.5) - 39.5).abs() < 1e-4);
    }

    #[test]
    fn lfo_ranges() {
        for wave in [Wave::Sine, Wave::Triangle] {
            let mut l = Lfo::new(wave);
            l.prepare(1_000.0);
            l.set_rate(3.0);
            let (mut lo, mut hi) = (0.0f32, 0.0f32);
            for _ in 0..1_000 {
                let v = l.tick();
                lo = lo.min(v);
                hi = hi.max(v);
            }
            assert!(lo < -0.99 && hi > 0.99 && lo >= -1.0 && hi <= 1.0);
        }
    }
}
