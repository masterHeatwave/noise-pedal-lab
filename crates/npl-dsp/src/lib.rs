// SPDX-License-Identifier: GPL-3.0-or-later
//! DSP building blocks for Noise Pedal Lab.
//!
//! Everything in this crate is:
//! - **real-time safe**: no allocation, locking or I/O in any `process`/`tick` method;
//! - **platform independent**: no browser, OS or threading code, so it runs
//!   unchanged in WebAssembly, native apps and plugins.
//!
//! Pedals (in `npl-pedals`) are assembled from these blocks.

pub mod biquad;
pub mod delay;
pub mod filter;
pub mod oversample;
pub mod pitch;
pub mod reverb;
pub mod shaper;
pub mod smoother;
pub mod supply;
pub mod tonestack;
pub mod util;

pub use biquad::Biquad;
pub use delay::{DelayLine, Lfo, Wave};
pub use filter::{DcBlocker, OnePoleHighpass, OnePoleLowpass, Svf, SvfOut};
pub use oversample::Oversampler2x;
pub use pitch::PitchShifter;
pub use reverb::SpaceReverb;
pub use smoother::Smoother;
pub use supply::StarvedSupply;
pub use tonestack::{ToneStack, ToneStackParts};
