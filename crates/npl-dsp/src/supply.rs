// SPDX-License-Identifier: GPL-3.0-or-later
//! A "starved" power supply: the trick behind sputtering, gating fuzzes.
//!
//! Real pedals with a starve/bias knob add resistance between the battery and
//! the circuit. The circuit's supply capacitor then drains whenever the circuit
//! draws more current (loud notes) and only slowly refills through that
//! resistance. A drooping supply shrinks the clipping headroom, and when it
//! falls far enough the active device stops working altogether. Once it stops
//! drawing current the supply recovers and the device restarts: a relaxation
//! cycle heard as rhythmic sputter.
//!
//! This is a behavioural model, not a component-level simulation:
//!
//! - `voltage` is normalised: 1.0 = full supply, 0.0 = nothing.
//! - [`StarvedSupply::rail`] is the clipping headroom the circuit should use.
//! - [`StarvedSupply::gate`] goes to 0 while the device has "dropped out".

/// Behavioural model of a supply rail fed through a starve resistor.
#[derive(Debug, Clone)]
pub struct StarvedSupply {
    voltage: f32,
    running: bool,
    gate: f32,
    // Coefficients (per sample)
    target: f32,
    charge_coeff: f32,
    drain_per_amp: f32,
    gate_coeff: f32,
    quiescent: f32,
}

impl Default for StarvedSupply {
    fn default() -> Self {
        let mut s = Self {
            voltage: 1.0,
            running: true,
            gate: 1.0,
            target: 1.0,
            charge_coeff: 0.0,
            drain_per_amp: 0.0,
            gate_coeff: 0.0,
            quiescent: 0.05,
        };
        s.configure(48_000.0, 0.0);
        s
    }
}

impl StarvedSupply {
    /// Supply level below which the device stops working.
    pub const DROPOUT: f32 = 0.14;
    /// Fraction of the open-circuit voltage the device needs before it
    /// restarts after a dropout (hysteresis).
    pub const RESTART_FRACTION: f32 = 0.55;

    /// Set sample rate and starve amount (0 = healthy supply, 1 = heavily starved).
    pub fn configure(&mut self, sample_rate: f32, starve: f32) {
        let starve = starve.clamp(0.0, 1.0);
        // More starve: lower open-circuit voltage and a slower refill.
        self.target = 1.0 - 0.5 * starve;
        let charge_ms = 1.5 + 50.0 * starve * starve;
        self.charge_coeff = 1.0 - (-1000.0 / (charge_ms * sample_rate)).exp();
        // Full-scale output current drains the capacitor at 120 units/s.
        self.drain_per_amp = 120.0 / sample_rate;
        // Device switching on/off is fast but not instant (~0.4 ms).
        self.gate_coeff = 1.0 - (-1000.0 / (0.4 * sample_rate)).exp();
    }

    pub fn reset(&mut self) {
        self.voltage = self.target;
        self.running = true;
        self.gate = 1.0;
    }

    /// Advance one sample. `draw` is the circuit's output magnitude (0..~1).
    #[inline]
    pub fn tick(&mut self, draw: f32) {
        let current = if self.running {
            self.quiescent + draw.abs()
        } else {
            0.0
        };
        self.voltage +=
            (self.target - self.voltage) * self.charge_coeff - current * self.drain_per_amp;
        self.voltage = self.voltage.clamp(0.0, 1.0);

        if self.running && self.voltage < Self::DROPOUT {
            self.running = false;
        } else if !self.running && self.voltage > Self::RESTART_FRACTION * self.target {
            self.running = true;
        }
        let g = if self.running { 1.0 } else { 0.0 };
        self.gate += (g - self.gate) * self.gate_coeff;
    }

    /// Normalised supply voltage (0..1).
    #[inline]
    pub fn voltage(&self) -> f32 {
        self.voltage
    }

    /// Clipping headroom for the circuit: tracks the supply, never quite zero.
    #[inline]
    pub fn rail(&self) -> f32 {
        0.05 + 0.95 * self.voltage
    }

    /// 1.0 while the device runs, fading to 0.0 when it drops out.
    #[inline]
    pub fn gate(&self) -> f32 {
        self.gate
    }

    #[inline]
    pub fn is_running(&self) -> bool {
        self.running
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    /// Count on/off transitions while the "circuit" outputs a loud signal
    /// limited by the rail and gated by the device state.
    fn transitions(starve: f32) -> usize {
        let mut s = StarvedSupply::default();
        s.configure(SR, starve);
        s.reset();
        let mut last = s.is_running();
        let mut count = 0;
        for _ in 0..(SR as usize) {
            let out = s.rail() * s.gate(); // a fully clipped stage
            s.tick(out);
            if s.is_running() != last {
                count += 1;
                last = s.is_running();
            }
        }
        count
    }

    #[test]
    fn healthy_supply_never_drops_out() {
        assert_eq!(transitions(0.0), 0);
    }

    #[test]
    fn starved_supply_sputters() {
        let n = transitions(1.0);
        assert!(n >= 4, "expected rhythmic dropouts, got {n} transitions");
    }

    #[test]
    fn voltage_stays_in_range() {
        let mut s = StarvedSupply::default();
        s.configure(SR, 1.0);
        for i in 0..100_000 {
            s.tick(if i % 2 == 0 { 50.0 } else { 0.0 });
            assert!((0.0..=1.0).contains(&s.voltage()));
        }
    }
}
