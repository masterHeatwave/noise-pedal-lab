// SPDX-License-Identifier: GPL-3.0-or-later
//! Parameter smoothing.
//!
//! Jumping a gain or cutoff instantly causes audible "zipper" clicks.
//! [`Smoother`] glides towards its target with a one-pole lowpass.

/// One-pole exponential parameter smoother.
#[derive(Debug, Clone)]
pub struct Smoother {
    current: f32,
    target: f32,
    coeff: f32,
    time_ms: f32,
}

impl Smoother {
    /// Create a smoother that settles to ~63% of a step in `time_ms`.
    pub fn new(initial: f32, time_ms: f32) -> Self {
        Self {
            current: initial,
            target: initial,
            coeff: 1.0,
            time_ms,
        }
    }

    /// Recompute the coefficient for a new sample rate.
    pub fn prepare(&mut self, sample_rate: f32) {
        let samples = (self.time_ms * 0.001 * sample_rate).max(1.0);
        self.coeff = 1.0 - (-1.0 / samples).exp();
    }

    /// Set the value to glide towards.
    #[inline]
    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    /// Jump straight to `value` (use on reset, never while audio is playing).
    pub fn snap(&mut self, value: f32) {
        self.current = value;
        self.target = value;
    }

    /// Advance one sample and return the smoothed value.
    #[inline]
    pub fn tick(&mut self) -> f32 {
        let next = self.current + (self.target - self.current) * self.coeff;
        // Snap once f32 precision stops us moving (otherwise the value stalls
        // just short of the target) or we're within 1e-6 of it.
        self.current = if next == self.current || (self.target - next).abs() < 1.0e-6 {
            self.target
        } else {
            next
        };
        self.current
    }

    /// The current (smoothed) value without advancing.
    #[inline]
    pub fn value(&self) -> f32 {
        self.current
    }

    /// The value being glided towards.
    #[inline]
    pub fn target(&self) -> f32 {
        self.target
    }

    /// True once the value is within `1e-5` of the target.
    #[inline]
    pub fn is_settled(&self) -> bool {
        (self.target - self.current).abs() < 1.0e-5
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converges_to_target() {
        let mut s = Smoother::new(0.0, 10.0);
        s.prepare(48_000.0);
        s.set_target(1.0);
        for _ in 0..48_000 {
            s.tick();
        }
        assert!(s.is_settled());
        assert!((s.value() - 1.0).abs() < 1e-5);
    }

    #[test]
    fn moves_gradually() {
        let mut s = Smoother::new(0.0, 10.0);
        s.prepare(48_000.0);
        s.set_target(1.0);
        let first = s.tick();
        assert!(first > 0.0 && first < 0.01, "first step was {first}");
    }
}
