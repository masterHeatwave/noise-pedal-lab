// SPDX-License-Identifier: GPL-3.0-or-later
//! Starve Machine: a sputtering, self-oscillating "industrial" fuzz.
//!
//! Inspired by starved, oscillating chip fuzzes. This is a behavioural model
//! (no public schematic was available), tuned by ear:
//!
//! ```text
//!               +------------------- 2x oversampled -------------------+
//!  in -> HPF -> | primary gain -> clip -> secondary gain -(+)-> asym clip | -> x gate -> tone -> DC block -> volume
//!               +---------------------------------------^-----------|-----+
//!                          resonant bandpass (pitch follows supply) <-+
//!  The output current drains the virtual supply (StarvedSupply), which sets
//!  `rail` (clipping headroom) and `gate` (chip drops out and restarts).
//! ```
//!
//! - **Primary / Secondary**: gain into each clipping stage.
//! - **Starve**: weakens the virtual power supply. The clipping headroom then
//!   collapses on loud notes; past a point the "chip" drops out and restarts
//!   rhythmically (sputter). It also lowers the pitch of the oscillation.
//! - The feedback loop sings on its own at high gain; the guitar and the
//!   sagging supply push it around (insect/helicopter noises).

use crate::{ParamDescriptor, Pedal, PedalDescriptor, Unit, ValueDisplay, clamp_param};
use npl_dsp::{
    DcBlocker, OnePoleHighpass, OnePoleLowpass, Oversampler2x, Smoother, StarvedSupply, Svf,
    shaper::asym_clip,
    util::{db_to_gain, sanitize},
};

const P_VOLUME: usize = 0;
const P_PRIMARY: usize = 1;
const P_SECONDARY: usize = 2;
const P_STARVE: usize = 3;

pub(crate) static DESCRIPTOR: PedalDescriptor = PedalDescriptor {
    id: "starve-machine",
    name: "Starve Machine",
    description: "Sputtering, self-oscillating fuzz with a starved power supply.",
    params: &[
        ParamDescriptor {
            id: "volume",
            name: "Volume",
            min: -36.0,
            max: 6.0,
            default: -14.0,
            unit: Unit::Decibels,
            group: "",
            options: &[],
            display: ValueDisplay::Auto,
        },
        ParamDescriptor {
            id: "primary",
            name: "Primary",
            min: 0.0,
            max: 1.0,
            default: 0.6,
            unit: Unit::Normalized,
            group: "",
            options: &[],
            display: ValueDisplay::Auto,
        },
        ParamDescriptor {
            id: "secondary",
            name: "Secondary",
            min: 0.0,
            max: 1.0,
            default: 0.4,
            unit: Unit::Normalized,
            group: "",
            options: &[],
            display: ValueDisplay::Auto,
        },
        ParamDescriptor {
            id: "starve",
            name: "Starve",
            min: 0.0,
            max: 1.0,
            default: 0.0,
            unit: Unit::Normalized,
            group: "",
            options: &[],
            display: ValueDisplay::Auto,
        },
    ],
    indicators: &[],
    presets_by: None,
};

/// Recompute supply coefficients every this many samples (they involve exp()).
const CONTROL_INTERVAL: u32 = 32;

#[derive(Debug)]
pub struct StarveMachine {
    sample_rate: f32,
    input_hp: OnePoleHighpass,
    os: Oversampler2x,
    feedback: Svf,
    supply: StarvedSupply,
    tone: OnePoleLowpass,
    dc: DcBlocker,
    volume: Smoother,
    primary: Smoother,
    secondary: Smoother,
    starve: Smoother,
    last_out: f32,
    control_counter: u32,
}

impl StarveMachine {
    pub fn new() -> Self {
        let mut p = Self {
            sample_rate: 48_000.0,
            input_hp: OnePoleHighpass::default(),
            os: Oversampler2x::new(),
            feedback: Svf::default(),
            supply: StarvedSupply::default(),
            tone: OnePoleLowpass::default(),
            dc: DcBlocker::default(),
            volume: Smoother::new(0.0, 30.0),
            primary: Smoother::new(0.0, 30.0),
            secondary: Smoother::new(0.0, 30.0),
            starve: Smoother::new(0.0, 60.0),
            last_out: 0.0,
            control_counter: 0,
        };
        for (i, d) in DESCRIPTOR.params.iter().enumerate() {
            p.set_param(i, d.default);
        }
        p.prepare(48_000.0, 128);
        p.reset();
        p
    }

    /// Update the slowly-changing pieces: supply character and oscillator pitch.
    fn update_control(&mut self) {
        let starve = self.starve.value();
        self.supply.configure(self.sample_rate, starve);
        // The oscillation drops in pitch as the supply sags and with more starve.
        let v = self.supply.voltage();
        let centre = 180.0 + 2_600.0 * v * v * (1.0 - 0.5 * starve);
        self.feedback.set(centre, 3.5);
    }
}

impl Default for StarveMachine {
    fn default() -> Self {
        Self::new()
    }
}

impl Pedal for StarveMachine {
    fn descriptor(&self) -> &'static PedalDescriptor {
        &DESCRIPTOR
    }

    fn prepare(&mut self, sample_rate: f32, _max_block: usize) {
        self.sample_rate = sample_rate;
        self.input_hp.prepare(sample_rate);
        self.input_hp.set_cutoff(70.0);
        self.feedback.prepare(sample_rate);
        self.tone.prepare(sample_rate);
        self.tone.set_cutoff(6_500.0);
        self.dc.prepare(sample_rate);
        for s in [
            &mut self.volume,
            &mut self.primary,
            &mut self.secondary,
            &mut self.starve,
        ] {
            s.prepare(sample_rate);
        }
        self.update_control();
    }

    fn reset(&mut self) {
        self.input_hp.reset();
        self.os.reset();
        self.feedback.reset();
        self.tone.reset();
        self.dc.reset();
        for s in [
            &mut self.volume,
            &mut self.primary,
            &mut self.secondary,
            &mut self.starve,
        ] {
            let t = s.target();
            s.snap(t);
        }
        self.update_control();
        self.supply.reset();
        self.last_out = 0.0;
        self.control_counter = 0;
    }

    fn set_param(&mut self, index: usize, value: f32) {
        let Some(p) = DESCRIPTOR.params.get(index) else {
            return;
        };
        let v = clamp_param(p, value);
        match index {
            P_VOLUME => self.volume.set_target(db_to_gain(v)),
            P_PRIMARY => self.primary.set_target(v),
            P_SECONDARY => self.secondary.set_target(v),
            P_STARVE => self.starve.set_target(v),
            _ => {}
        }
    }

    fn process(&mut self, buf: &mut [f32]) {
        for x in buf.iter_mut() {
            let volume = self.volume.tick();
            let primary = self.primary.tick();
            let secondary = self.secondary.tick();
            let starve = self.starve.tick();
            // Primary: +6 .. +46 dB. Secondary: 0 .. +36 dB.
            let g1 = db_to_gain(6.0 + 40.0 * primary);
            let g2 = db_to_gain(36.0 * secondary);

            if self.control_counter == 0 {
                self.update_control();
            }
            self.control_counter = (self.control_counter + 1) % CONTROL_INTERVAL;

            let rail = self.supply.rail();
            // Loop gain rises with the secondary gain and with starve. The
            // bandpass peaks at Q (3.5), so the loop sings once
            // fb_gain * 3.5 > 1: only towards high Secondary + Starve.
            let fb_gain = 0.42 * secondary * (0.4 + 0.6 * starve);
            let fb = sanitize(self.feedback.tick(self.last_out).band) * fb_gain;
            let bias = 0.2 + 0.7 * starve;

            let input = self.input_hp.tick(*x);
            let stage = self.os.process(input, |u| {
                let s1 = rail * (g1 * u / rail).tanh();
                rail * asym_clip((g2 * s1 + fb) / rail, bias)
            });

            self.supply.tick(stage);
            let y = stage * self.supply.gate();
            self.last_out = sanitize(y);

            // Partial make-up gain: starving makes the circuit quieter, but
            // not so much that the knob just turns the pedal down.
            let makeup = 1.0 / (0.25 + 0.75 * (1.0 - 0.5 * starve)).powi(2);
            let y = self.dc.tick(self.tone.tick(y));
            *x = y * volume * makeup;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::f32::consts::PI;

    const SR: f32 = 48_000.0;

    fn pedal(secondary: f32, starve: f32) -> StarveMachine {
        let mut p = StarveMachine::new();
        p.prepare(SR, 128);
        p.set_param(P_SECONDARY, secondary);
        p.set_param(P_STARVE, starve);
        p.reset();
        p
    }

    /// One second of a sustained 110 Hz "string" at DI level.
    fn note() -> Vec<f32> {
        (0..SR as usize)
            .map(|i| 0.3 * (2.0 * PI * 110.0 * i as f32 / SR).sin())
            .collect()
    }

    /// Fraction of 10 ms windows (after the first 100 ms) that are near-silent.
    fn gap_fraction(y: &[f32]) -> f32 {
        let rms: Vec<f32> = y[4_800..]
            .chunks(480)
            .map(|w| (w.iter().map(|v| v * v).sum::<f32>() / w.len() as f32).sqrt())
            .collect();
        let max = rms.iter().cloned().fold(0.0, f32::max);
        rms.iter().filter(|&&r| r < max * 0.05).count() as f32 / rms.len() as f32
    }

    #[test]
    fn healthy_supply_does_not_sputter() {
        let mut p = pedal(0.4, 0.0);
        let mut y = note();
        p.process(&mut y);
        assert!(gap_fraction(&y) < 0.01, "gaps: {}", gap_fraction(&y));
    }

    #[test]
    fn full_starve_sputters() {
        let mut p = pedal(0.4, 1.0);
        let mut y = note();
        p.process(&mut y);
        let gaps = gap_fraction(&y);
        assert!(gaps > 0.05, "expected dropouts, gaps: {gaps}");
        assert!(gaps < 0.9, "should still be audible, gaps: {gaps}");
    }

    /// RMS during one second of silence after a note.
    fn ring_out(secondary: f32, starve: f32) -> f32 {
        let mut p = pedal(secondary, starve);
        let mut y = note();
        p.process(&mut y);
        let mut tail = vec![0.0f32; SR as usize];
        p.process(&mut tail);
        (tail[24_000..].iter().map(|v| v * v).sum::<f32>() / 24_000.0).sqrt()
    }

    #[test]
    fn oscillates_only_when_pushed() {
        assert!(ring_out(0.4, 0.0) < 1e-4, "should fall silent");
        assert!(
            ring_out(1.0, 1.0) > 1e-3,
            "should keep singing at max Secondary + Starve"
        );
    }
}
