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
    /// A speed or size ratio, printed as e.g. "1.5x".
    Multiplier,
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
            Unit::Multiplier => "x",
        }
    }
}

/// How a knob position maps to the value printed next to it.
///
/// Used by [`ValueDisplay::ByChoice`]; pedals also call [`Scale::at`] in their
/// DSP so that what the UI shows is exactly what the pedal does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Scale {
    /// `lo + (hi - lo) * knob^curve` for a 0..1 knob, shown in `unit`.
    Power {
        lo: f32,
        hi: f32,
        curve: f32,
        unit: Unit,
    },
    /// `lo * (hi / lo)^knob` (equal ratios per turn) for a 0..1 knob, shown in `unit`.
    Exp { lo: f32, hi: f32, unit: Unit },
}

impl Scale {
    /// The shown value for a 0..1 knob position (clamped).
    pub fn at(&self, knob: f32) -> f32 {
        let k = if knob.is_nan() {
            0.0
        } else {
            knob.clamp(0.0, 1.0)
        };
        match *self {
            Scale::Power { lo, hi, curve, .. } => lo + (hi - lo) * k.powf(curve),
            Scale::Exp { lo, hi, .. } => lo * (hi / lo).powf(k),
        }
    }

    pub fn unit(&self) -> Unit {
        match *self {
            Scale::Power { unit, .. } | Scale::Exp { unit, .. } => unit,
        }
    }
}

/// Formatting hint for the UI: how to turn a parameter value into the label
/// the real pedal would print. The stored value never changes, so presets and
/// render-cli `--set` values stay compatible.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ValueDisplay {
    /// Format by [`ParamDescriptor::unit`]. A [`Unit::Normalized`] knob reads
    /// as a 0–10 dial (value × 10, so a 0..1.15 knob goes to 11.5).
    Auto,
    /// A numbered dial: `min..max` is printed as `from..to` (e.g. 1–10).
    Dial { from: f32, to: f32 },
    /// The meaning depends on the [`Unit::Choice`] parameter with id `choice`:
    /// `scales[option]` maps this 0..1 knob to a value (e.g. a delay time per mode).
    ByChoice {
        choice: &'static str,
        scales: &'static [Scale],
    },
    /// A knob with detents: position `round(knob * (n - 1))` selects `values[i]`
    /// (in `unit`). If the switch with id `glide` is on, the knob instead sweeps
    /// continuously from the first to the last value (equal ratios per turn).
    Detents {
        values: &'static [f32],
        unit: Unit,
        glide: Option<&'static str>,
    },
}

/// The value a [`ValueDisplay::Detents`] knob selects (shared by DSP and tests).
pub fn detent_value(values: &[f32], knob: f32, glide: bool) -> f32 {
    let (Some(&first), Some(&last)) = (values.first(), values.last()) else {
        return 0.0;
    };
    let k = if knob.is_nan() {
        0.0
    } else {
        knob.clamp(0.0, 1.0)
    };
    if glide {
        first * (last / first).powf(k)
    } else {
        values[(k * (values.len() - 1) as f32).round() as usize]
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
    /// How the UI prints the value (see [`ValueDisplay`]).
    pub display: ValueDisplay,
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
        display: ValueDisplay::Auto,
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
        display: ValueDisplay::Auto,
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
        display: ValueDisplay::Auto,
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
        display: ValueDisplay::Auto,
    }
}

impl ParamDescriptor {
    /// Same parameter with a different [`ValueDisplay`] (for `const` items).
    pub const fn shown(self, display: ValueDisplay) -> Self {
        ParamDescriptor { display, ..self }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scales_map_the_knob() {
        let p = Scale::Power {
            lo: 10.0,
            hi: 110.0,
            curve: 2.0,
            unit: Unit::Milliseconds,
        };
        assert_eq!(p.at(0.0), 10.0);
        assert_eq!(p.at(0.5), 35.0);
        assert_eq!(p.at(2.0), 110.0);
        assert_eq!(p.at(f32::NAN), 10.0);
        let e = Scale::Exp {
            lo: 1.0,
            hi: 16.0,
            unit: Unit::Multiplier,
        };
        assert!((e.at(0.5) - 4.0).abs() < 1e-5);
        assert_eq!(e.unit(), Unit::Multiplier);
    }

    #[test]
    fn detents_snap_or_glide() {
        let v = [1.0, 2.0, 4.0];
        assert_eq!(detent_value(&v, 0.2, false), 1.0);
        assert_eq!(detent_value(&v, 0.3, false), 2.0);
        assert_eq!(detent_value(&v, 1.0, false), 4.0);
        assert!((detent_value(&v, 0.25, true) - 2f32.powf(0.5)).abs() < 1e-5);
        assert_eq!(detent_value(&v, -1.0, true), 1.0);
        assert_eq!(detent_value(&[], 0.5, true), 0.0);
    }
}
