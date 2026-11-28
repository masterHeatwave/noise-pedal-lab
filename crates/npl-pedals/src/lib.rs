// SPDX-License-Identifier: GPL-3.0-or-later
//! Pedal models for Noise Pedal Lab.
//!
//! Every pedal implements [`Pedal`] and publishes a static [`PedalDescriptor`].
//! The UI is generated from descriptors, so adding a pedal means:
//!
//! 1. create a module here implementing [`Pedal`];
//! 2. add it to [`REGISTRY`];
//! 3. add a test in `tests/all_pedals.rs` (the shared safety tests run automatically).
//!
//! Pedals are *inspired by* real circuits but use original names.

mod boost;
mod dark_matter_engine;
mod echo_archive;
mod proto_fuzz;
mod starve_machine;
mod tidal_memory;
mod velvet_amp;
mod vox_machine;

pub use boost::Boost;
pub use dark_matter_engine::DarkMatterEngine;
pub use echo_archive::EchoArchive;
pub use proto_fuzz::ProtoFuzz;
pub use starve_machine::StarveMachine;
pub use tidal_memory::TidalMemory;
pub use velvet_amp::VelvetAmp;
pub use vox_machine::VoxMachine;

/// Display unit of a parameter, used by the UI to format values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    /// A plain 0..1 knob position.
    Normalized,
    Decibels,
    Hertz,
    Percent,
    Milliseconds,
    Seconds,
    Semitones,
    /// An on/off switch: 0.0 = off, 1.0 = on (values >= 0.5 count as on).
    Switch,
    /// One of several named options (see [`ParamDescriptor::options`]);
    /// the value is the option index (0, 1, 2...).
    Choice,
    /// A momentary push button / footswitch: 1.0 while held, 0.0 when released.
    Momentary,
}

impl Unit {
    pub fn as_str(self) -> &'static str {
        match self {
            Unit::Normalized => "",
            Unit::Decibels => "dB",
            Unit::Hertz => "Hz",
            Unit::Percent => "%",
            Unit::Milliseconds => "ms",
            Unit::Seconds => "s",
            Unit::Semitones => "st",
            Unit::Switch => "switch",
            Unit::Choice => "choice",
            Unit::Momentary => "momentary",
        }
    }
}

/// Static description of one knob or switch.
#[derive(Debug, Clone, Copy)]
pub struct ParamDescriptor {
    /// Stable identifier used in presets. Never rename once released.
    pub id: &'static str,
    /// Label shown on the pedal.
    pub name: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub unit: Unit,
    /// Section label for pedals with several parts (e.g. "Delay"); "" if none.
    pub group: &'static str,
    /// Option labels for [`Unit::Choice`] parameters; empty otherwise.
    pub options: &'static [&'static str],
}

/// Static description of a pedal model.
#[derive(Debug, Clone, Copy)]
pub struct PedalDescriptor {
    /// Stable identifier used in presets. Never rename once released.
    pub id: &'static str,
    pub name: &'static str,
    /// One line describing the sound.
    pub description: &'static str,
    pub params: &'static [ParamDescriptor],
    /// Names of status lights the pedal exposes (e.g. "Beat", "Loop"), read
    /// with [`Pedal::indicator`]. Empty for most pedals.
    pub indicators: &'static [&'static str],
    /// If set, the UI offers one stored preset per option of this
    /// [`Unit::Choice`] parameter (by id), like a delay with a preset per mode.
    pub presets_by: Option<&'static str>,
}

/// The interface every pedal implements.
///
/// Real-time contract: `set_param` and `process` must not allocate, lock,
/// block or perform I/O. Allocate everything in `prepare`.
pub trait Pedal: Send {
    /// The pedal's static description.
    fn descriptor(&self) -> &'static PedalDescriptor;

    /// Called before processing starts and whenever the sample rate or the
    /// maximum block size changes. May allocate.
    fn prepare(&mut self, sample_rate: f32, max_block: usize);

    /// Clear all internal state (filters, delay lines) without changing params.
    fn reset(&mut self);

    /// Set parameter `index` (position in `descriptor().params`), in its own units.
    /// Out-of-range values are clamped; unknown indices are ignored.
    fn set_param(&mut self, index: usize, value: f32);

    /// Process a mono block in place.
    fn process(&mut self, buf: &mut [f32]);

    /// Process a stereo block in place (`left` and `right` have equal length).
    ///
    /// The default is for mono pedals: sum to mono, process, copy to both sides.
    /// Stereo pedals override it.
    fn process_stereo(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right.iter()) {
            *l = 0.5 * (*l + *r);
        }
        self.process(left);
        right.copy_from_slice(left);
    }

    /// Current value of status light `index` (see
    /// [`PedalDescriptor::indicators`]): 0.0 = off, 1.0 = fully lit.
    fn indicator(&self, _index: usize) -> f32 {
        0.0
    }

    /// The pedal's footswitch was switched (bypass on/off). Called at once, so
    /// pedals with secondary footswitch functions can react. Default: nothing.
    fn bypass_changed(&mut self, _bypassed: bool) {}

    /// Called when a bypass fade-out has finished. Default: [`Pedal::reset`],
    /// so re-engaging starts clean. Pedals that keep memory while bypassed
    /// (e.g. a looper) override it.
    fn bypass_finished(&mut self) {
        self.reset();
    }
}

/// A constructor for a pedal model.
pub type PedalFactory = fn() -> Box<dyn Pedal>;

/// Every available pedal, in display order. Indices are used by the WebAssembly
/// API, so append new pedals at the end.
pub const REGISTRY: &[(&PedalDescriptor, PedalFactory)] = &[
    (&boost::DESCRIPTOR, || Box::new(Boost::new())),
    (&proto_fuzz::DESCRIPTOR, || Box::new(ProtoFuzz::new())),
    (&starve_machine::DESCRIPTOR, || {
        Box::new(StarveMachine::new())
    }),
    (&dark_matter_engine::DESCRIPTOR, || {
        Box::new(DarkMatterEngine::new())
    }),
    (&echo_archive::DESCRIPTOR, || Box::new(EchoArchive::new())),
    (&velvet_amp::DESCRIPTOR, || Box::new(VelvetAmp::new())),
    (&vox_machine::DESCRIPTOR, || Box::new(VoxMachine::new())),
    (&tidal_memory::DESCRIPTOR, || Box::new(TidalMemory::new())),
];

/// Create a pedal by its stable id.
pub fn create(id: &str) -> Option<Box<dyn Pedal>> {
    REGISTRY
        .iter()
        .find(|(d, _)| d.id == id)
        .map(|(_, make)| make())
}

/// A parameter with no group (the common case). Use in `const`/`static` items:
/// `ParamDescriptor { group: "Delay", ..param("time", "Time", 20.0, 1000.0, 400.0, Unit::Milliseconds) }`.
pub const fn param(
    id: &'static str,
    name: &'static str,
    min: f32,
    max: f32,
    default: f32,
    unit: Unit,
) -> ParamDescriptor {
    ParamDescriptor {
        id,
        name,
        min,
        max,
        default,
        unit,
        group: "",
        options: &[],
    }
}

/// An on/off switch parameter in a group.
pub const fn switch(
    id: &'static str,
    name: &'static str,
    default_on: bool,
    group: &'static str,
) -> ParamDescriptor {
    ParamDescriptor {
        id,
        name,
        min: 0.0,
        max: 1.0,
        default: if default_on { 1.0 } else { 0.0 },
        unit: Unit::Switch,
        group,
        options: &[],
    }
}

/// A choice parameter: one of `options`, value = option index.
pub const fn choice(
    id: &'static str,
    name: &'static str,
    options: &'static [&'static str],
    default: usize,
) -> ParamDescriptor {
    ParamDescriptor {
        id,
        name,
        min: 0.0,
        max: (options.len() - 1) as f32,
        default: default as f32,
        unit: Unit::Choice,
        group: "",
        options,
    }
}

/// A momentary button: 1.0 while held, 0.0 otherwise.
pub const fn momentary(id: &'static str, name: &'static str) -> ParamDescriptor {
    ParamDescriptor {
        id,
        name,
        min: 0.0,
        max: 1.0,
        default: 0.0,
        unit: Unit::Momentary,
        group: "",
        options: &[],
    }
}

/// Clamp `value` into a parameter's range.
#[inline]
pub(crate) fn clamp_param(p: &ParamDescriptor, value: f32) -> f32 {
    if value.is_nan() {
        p.default
    } else {
        value.clamp(p.min, p.max)
    }
}
