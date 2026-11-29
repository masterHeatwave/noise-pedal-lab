// SPDX-License-Identifier: GPL-3.0-or-later
//! Proto Fuzz: a first "grey-box" fuzz used to exercise the engine end to end.
//!
//! Signal chain: input highpass (coupling capacitor) -> drive -> asymmetric
//! soft clipper -> second hard-ish clipping stage -> tone lowpass -> DC blocker
//! -> output level.
//!
//! TODO(phase-2): oversampling + ADAA around the clippers, and replace the
//! grey-box stages with a proper circuit model.

use crate::{ParamDescriptor, Pedal, PedalDescriptor, Unit, ValueDisplay, clamp_param};
use npl_dsp::{
    DcBlocker, OnePoleHighpass, OnePoleLowpass, Smoother,
    shaper::{asym_clip, soft_clip},
    util::{db_to_gain, map_log},
};

const P_FUZZ: usize = 0;
const P_TONE: usize = 1;
const P_LEVEL: usize = 2;

pub(crate) static DESCRIPTOR: PedalDescriptor = PedalDescriptor {
    id: "proto-fuzz",
    name: "Proto Fuzz",
    description: "Two-stage grey-box fuzz. A starting point, not a final model.",
    params: &[
        ParamDescriptor {
            id: "fuzz",
            name: "Fuzz",
            min: 0.0,
            max: 1.0,
            default: 0.6,
            unit: Unit::Normalized,
            group: "",
            options: &[],
            display: ValueDisplay::Auto,
        },
        ParamDescriptor {
            id: "tone",
            name: "Tone",
            min: 0.0,
            max: 1.0,
            default: 0.5,
            unit: Unit::Normalized,
            group: "",
            options: &[],
            display: ValueDisplay::Auto,
        },
        ParamDescriptor {
            id: "level",
            name: "Level",
            min: -36.0,
            max: 6.0,
            default: -12.0,
            unit: Unit::Decibels,
            group: "",
            options: &[],
            display: ValueDisplay::Auto,
        },
    ],
    indicators: &[],
    presets_by: None,
};

#[derive(Debug)]
pub struct ProtoFuzz {
    input_hp: OnePoleHighpass,
    tone_lp: OnePoleLowpass,
    dc: DcBlocker,
    drive: Smoother,
    tone: Smoother,
    level: Smoother,
}

impl ProtoFuzz {
    pub fn new() -> Self {
        let mut p = Self {
            input_hp: OnePoleHighpass::default(),
            tone_lp: OnePoleLowpass::default(),
            dc: DcBlocker::default(),
            drive: Smoother::new(0.0, 30.0),
            tone: Smoother::new(0.0, 30.0),
            level: Smoother::new(0.0, 30.0),
        };
        for (i, d) in DESCRIPTOR.params.iter().enumerate() {
            p.set_param(i, d.default);
        }
        p.reset();
        p
    }

    /// Fuzz knob (0..1) to linear pre-clip gain: +6 dB .. +54 dB.
    fn drive_gain(knob: f32) -> f32 {
        db_to_gain(6.0 + 48.0 * knob)
    }

    /// Tone knob (0..1) to lowpass cutoff: 600 Hz .. 8 kHz.
    fn tone_cutoff(knob: f32) -> f32 {
        map_log(knob, 600.0, 8_000.0)
    }
}

impl Default for ProtoFuzz {
    fn default() -> Self {
        Self::new()
    }
}

impl Pedal for ProtoFuzz {
    fn descriptor(&self) -> &'static PedalDescriptor {
        &DESCRIPTOR
    }

    fn prepare(&mut self, sample_rate: f32, _max_block: usize) {
        self.input_hp.prepare(sample_rate);
        self.input_hp.set_cutoff(80.0);
        self.tone_lp.prepare(sample_rate);
        self.dc.prepare(sample_rate);
        self.drive.prepare(sample_rate);
        self.tone.prepare(sample_rate);
        self.level.prepare(sample_rate);
        self.tone_lp.set_cutoff(self.tone.value());
    }

    fn reset(&mut self) {
        self.input_hp.reset();
        self.tone_lp.reset();
        self.dc.reset();
        for s in [&mut self.drive, &mut self.tone, &mut self.level] {
            let t = s.target();
            s.snap(t);
        }
    }

    fn set_param(&mut self, index: usize, value: f32) {
        let Some(p) = DESCRIPTOR.params.get(index) else {
            return;
        };
        let v = clamp_param(p, value);
        match index {
            P_FUZZ => self.drive.set_target(Self::drive_gain(v)),
            P_TONE => self.tone.set_target(Self::tone_cutoff(v)),
            P_LEVEL => self.level.set_target(db_to_gain(v)),
            _ => {}
        }
    }

    fn process(&mut self, buf: &mut [f32]) {
        for x in buf.iter_mut() {
            let drive = self.drive.tick();
            let level = self.level.tick();
            if !self.tone.is_settled() {
                self.tone_lp.set_cutoff(self.tone.tick());
            }

            let mut y = self.input_hp.tick(*x);
            y = asym_clip(y * drive, 0.35);
            y = soft_clip(y * 3.0);
            y = self.tone_lp.tick(y);
            y = self.dc.tick(y);
            *x = y * level;
        }
    }
}
