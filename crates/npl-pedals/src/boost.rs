// SPDX-License-Identifier: GPL-3.0-or-later
//! A clean boost: the simplest possible pedal, used to test the whole signal path.

use crate::{ParamDescriptor, Pedal, PedalDescriptor, Unit, ValueDisplay, clamp_param};
use npl_dsp::{Smoother, util::db_to_gain};

pub(crate) static DESCRIPTOR: PedalDescriptor = PedalDescriptor {
    id: "boost",
    name: "Clean Boost",
    description: "Transparent volume boost or cut.",
    params: &[ParamDescriptor {
        id: "level",
        name: "Level",
        min: -24.0,
        max: 24.0,
        default: 0.0,
        unit: Unit::Decibels,
        group: "",
        options: &[],
        display: ValueDisplay::Auto,
    }],
    indicators: &[],
    presets_by: None,
};

#[derive(Debug)]
pub struct Boost {
    gain: Smoother,
}

impl Boost {
    pub fn new() -> Self {
        Self {
            gain: Smoother::new(1.0, 20.0),
        }
    }
}

impl Default for Boost {
    fn default() -> Self {
        Self::new()
    }
}

impl Pedal for Boost {
    fn descriptor(&self) -> &'static PedalDescriptor {
        &DESCRIPTOR
    }

    fn prepare(&mut self, sample_rate: f32, _max_block: usize) {
        self.gain.prepare(sample_rate);
    }

    fn reset(&mut self) {
        let target = self.gain.target();
        self.gain.snap(target);
    }

    fn set_param(&mut self, index: usize, value: f32) {
        if let Some(p) = DESCRIPTOR.params.get(index) {
            self.gain.set_target(db_to_gain(clamp_param(p, value)));
        }
    }

    fn process(&mut self, buf: &mut [f32]) {
        for x in buf.iter_mut() {
            *x *= self.gain.tick();
        }
    }
}
