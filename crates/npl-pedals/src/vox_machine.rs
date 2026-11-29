// SPDX-License-Identifier: GPL-3.0-or-later
//! Vox Machine: a low-fidelity 8-bit pitch transposer, inspired by the
//! cult "robot" pedals that resynthesize guitar through a tiny
//! microcontroller.
//!
//! Controls (as on the original layout):
//!
//! * **Volume**: output level.
//! * **Mode**: Normal, Octave Down, Octave Up, Arpeggiator.
//! * **Control**: pitch. Fully clockwise is the mode's top pitch (unison,
//!   one octave down, one octave up); turning it down bends the pitch lower.
//!   In Arpeggiator it sets how fast the pitch steps through its sequence.
//!
//! How the sound is made, stage by stage, like the hardware:
//!
//! 1. **Input buffer**: an op-amp with gain that rounds off into its rails,
//!    giving a touch of fuzz and compression before conversion.
//! 2. **Anti-alias filter** (2-pole, ~7 kHz) and an **8-bit converter**
//!    sampling at 18 kHz, with no dither: that is where the grit lives.
//! 3. **Transposer**: two read heads sweep through a short memory at the new
//!    speed and crossfade, the classic granular pitch shift (with its
//!    characteristic warble on chords).
//! 4. **8-bit DAC** with sample-and-hold output, then an **analog
//!    reconstruction filter** (2-pole ~5.5 kHz + 1-pole) that rounds the
//!    steps into a warm, synthetic, slightly vocal tone.

use crate::{ParamDescriptor, Pedal, PedalDescriptor, Unit, ValueDisplay, choice, clamp_param};
use npl_dsp::{DcBlocker, OnePoleHighpass, OnePoleLowpass, Smoother, Svf, util::sanitize};

const VOLUME: usize = 0;
const MODE: usize = 1;
const CONTROL: usize = 2;

const MODES: &[&str] = &["Normal", "Octave Down", "Octave Up", "Arpeggiator"];

const fn knob(id: &'static str, name: &'static str, default: f32) -> ParamDescriptor {
    ParamDescriptor {
        id,
        name,
        min: 0.0,
        max: 1.0,
        default,
        unit: Unit::Normalized,
        group: "",
        options: &[],
        display: ValueDisplay::Auto,
    }
}

pub(crate) static DESCRIPTOR: PedalDescriptor = PedalDescriptor {
    id: "vox-machine",
    name: "Vox Machine",
    description: "8-bit lo-fi pitch transposer: synthetic octaves, bends and an arpeggiator.",
    params: &[
        knob("volume", "Volume", 0.6),
        choice("mode", "Mode", MODES, 0),
        knob("control", "Control", 1.0),
    ],
    indicators: &[],
    presets_by: None,
};

/// The converter's sample rate.
const CONVERTER_RATE: f32 = 18_000.0;
/// 8-bit converter: 256 levels across +-1.
const LEVELS: f32 = 127.5;
/// Transposer memory and grain window, in converter samples.
const MEMORY: usize = 4096;
const WINDOW: f32 = 900.0;
/// Input buffer gain into the op-amp's soft rails.
const INPUT_GAIN: f32 = 3.0;
/// Arpeggio, in semitones (up and back down an octave-and-fifth stack).
const ARPEGGIO: [f32; 8] = [0.0, 7.0, 12.0, 19.0, 24.0, 19.0, 12.0, 7.0];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Normal,
    OctaveDown,
    OctaveUp,
    Arpeggiator,
}

#[derive(Debug)]
pub struct VoxMachine {
    sample_rate: f32,
    // analog front end
    input_hp: OnePoleHighpass,
    anti_alias: Svf,
    // converter
    phase: f32,
    step: f32,
    memory: Vec<f32>,
    write: usize,
    head: f32,
    held: f32,
    // analog back end
    recon: Svf,
    recon2: OnePoleLowpass,
    dc: DcBlocker,
    // controls
    volume: Smoother,
    control: f32,
    ratio: Smoother,
    mode: Mode,
    arp_phase: f32,
    arp_step: usize,
}

impl VoxMachine {
    pub fn new() -> Self {
        let mut p = Self {
            sample_rate: 48_000.0,
            input_hp: OnePoleHighpass::new(48_000.0, 40.0),
            anti_alias: Svf::default(),
            phase: 0.0,
            step: CONVERTER_RATE / 48_000.0,
            memory: Vec::new(),
            write: 0,
            head: 0.0,
            held: 0.0,
            recon: Svf::default(),
            recon2: OnePoleLowpass::new(48_000.0, 9_000.0),
            dc: DcBlocker::new(48_000.0),
            volume: Smoother::new(0.9, 20.0),
            control: 1.0,
            ratio: Smoother::new(1.0, 25.0),
            mode: Mode::Normal,
            arp_phase: 0.0,
            arp_step: 0,
        };
        for (i, d) in DESCRIPTOR.params.iter().enumerate() {
            p.set_param(i, d.default);
        }
        p.prepare(48_000.0, 128);
        p
    }

    /// Playback-speed ratio for the current mode and Control position.
    fn target_ratio(&self) -> f32 {
        let down = 1.0 - self.control;
        let semis = match self.mode {
            Mode::Normal => -24.0 * down,
            Mode::OctaveDown => -12.0 - 12.0 * down,
            Mode::OctaveUp => 12.0 - 24.0 * down,
            Mode::Arpeggiator => ARPEGGIO[self.arp_step],
        };
        2f32.powf(semis / 12.0)
    }

    /// Arpeggio rate: 1.5 Hz (Control down) to 16 Hz (Control up).
    fn arp_rate(&self) -> f32 {
        1.5 * (16.0f32 / 1.5).powf(self.control)
    }

    #[inline]
    fn quantize(x: f32) -> f32 {
        // Mid-tread, so silence converts to exact silence.
        (x.clamp(-1.0, 1.0) * LEVELS).round() / LEVELS
    }

    /// One converter-rate step: sample, store, read through two heads, convert back.
    #[inline]
    fn converter_tick(&mut self, input: f32) {
        let x = Self::quantize(input);
        self.memory[self.write] = x;
        self.write = (self.write + 1) % MEMORY;

        // The heads move through the memory at (1 - ratio) relative to the writer.
        let ratio = self.ratio.value();
        self.head += 1.0 - ratio;
        self.head = self.head.rem_euclid(WINDOW);
        let mut y = 0.0;
        for k in 0..2 {
            let d = (self.head + k as f32 * WINDOW * 0.5).rem_euclid(WINDOW) + 2.0;
            // Triangular crossfade: each head is silent where it jumps.
            let w = 1.0 - (2.0 * (d - 2.0) / WINDOW - 1.0).abs();
            y += w * self.read(d);
        }
        self.held = Self::quantize(y);
    }

    #[inline]
    fn read(&self, delay: f32) -> f32 {
        let pos = self.write as f32 - delay;
        let pos = pos.rem_euclid(MEMORY as f32);
        let i0 = pos as usize % MEMORY;
        let i1 = (i0 + 1) % MEMORY;
        let f = pos - pos.floor();
        self.memory[i0] + f * (self.memory[i1] - self.memory[i0])
    }

    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        // Arpeggiator clock.
        if self.mode == Mode::Arpeggiator {
            self.arp_phase += self.arp_rate() / self.sample_rate;
            if self.arp_phase >= 1.0 {
                self.arp_phase -= 1.0;
                self.arp_step = (self.arp_step + 1) % ARPEGGIO.len();
                // Steps jump, like the hardware: no glide between notes.
                let r = self.target_ratio();
                self.ratio.snap(r);
            }
        } else {
            let r = self.target_ratio();
            self.ratio.set_target(r);
        }
        self.ratio.tick();

        // Analog input: buffer gain into soft op-amp rails, then anti-alias.
        let x = self.input_hp.tick(x);
        let x = (x * INPUT_GAIN).tanh() * 0.8;
        let x = self.anti_alias.tick(x).low;

        // Converter clock.
        self.phase += self.step;
        while self.phase >= 1.0 {
            self.phase -= 1.0;
            self.converter_tick(x);
        }

        // DAC hold -> reconstruction filter -> output.
        let y = self.recon2.tick(self.recon.tick(self.held).low);
        sanitize(self.dc.tick(y) * self.volume.tick())
    }
}

impl Default for VoxMachine {
    fn default() -> Self {
        Self::new()
    }
}

impl Pedal for VoxMachine {
    fn descriptor(&self) -> &'static PedalDescriptor {
        &DESCRIPTOR
    }

    fn prepare(&mut self, sample_rate: f32, _max_block: usize) {
        self.sample_rate = sample_rate;
        self.step = CONVERTER_RATE / sample_rate;
        self.input_hp.prepare(sample_rate);
        self.anti_alias.prepare(sample_rate);
        self.anti_alias.set(7_000.0, 0.707);
        self.recon.prepare(sample_rate);
        self.recon.set(5_500.0, 0.75);
        self.recon2.prepare(sample_rate);
        self.dc.prepare(sample_rate);
        self.volume.prepare(sample_rate);
        self.ratio.prepare(sample_rate);
        self.memory = vec![0.0; MEMORY];
        self.reset();
    }

    fn reset(&mut self) {
        self.input_hp.reset();
        self.anti_alias.reset();
        self.recon.reset();
        self.recon2.reset();
        self.dc.reset();
        self.memory.fill(0.0);
        self.write = 0;
        self.head = 0.0;
        self.held = 0.0;
        self.phase = 0.0;
        self.arp_phase = 0.0;
        self.arp_step = 0;
        let v = self.volume.target();
        self.volume.snap(v);
        let r = self.target_ratio();
        self.ratio.snap(r);
    }

    fn set_param(&mut self, index: usize, value: f32) {
        let Some(d) = DESCRIPTOR.params.get(index) else {
            return;
        };
        let v = clamp_param(d, value);
        match index {
            // Audio-taper volume: unity a little past noon, ~+8 dB at full.
            VOLUME => self.volume.set_target(2.5 * v * v),
            MODE => {
                self.mode = match v.round() as usize {
                    0 => Mode::Normal,
                    1 => Mode::OctaveDown,
                    2 => Mode::OctaveUp,
                    _ => Mode::Arpeggiator,
                };
                self.arp_step = 0;
            }
            CONTROL => self.control = v,
            _ => {}
        }
    }

    fn process(&mut self, buf: &mut [f32]) {
        for x in buf.iter_mut() {
            *x = self.tick(*x);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::f32::consts::PI;

    const SR: f32 = 48_000.0;

    fn pedal(settings: &[(usize, f32)]) -> VoxMachine {
        let mut p = VoxMachine::new();
        p.prepare(SR, 128);
        for &(i, v) in settings {
            p.set_param(i, v);
        }
        p.reset();
        p
    }

    /// Strongest frequency (Hz) in the second half of the output for a sine input.
    fn dominant(p: &mut VoxMachine, freq: f32) -> f32 {
        let n = 1 << 15;
        let mut buf: Vec<f32> = (0..n)
            .map(|i| 0.4 * (2.0 * PI * freq * i as f32 / SR).sin())
            .collect();
        p.process(&mut buf);
        let tail = &buf[n / 2..];
        // Coarse DFT scan from 40 Hz to 2 kHz in 2 Hz steps.
        let mut best = (0.0, 0.0);
        let mut f = 40.0;
        while f < 2_000.0 {
            let (mut re, mut im) = (0.0f32, 0.0f32);
            for (i, v) in tail.iter().enumerate() {
                let ph = 2.0 * PI * f * i as f32 / SR;
                re += v * ph.cos();
                im += v * ph.sin();
            }
            let m = re * re + im * im;
            if m > best.1 {
                best = (f, m);
            }
            f += 2.0;
        }
        best.0
    }

    #[test]
    fn modes_transpose_to_the_right_octave() {
        let near = |got: f32, want: f32| (got / want - 1.0).abs() < 0.05;
        let f = 330.0;
        let n = dominant(&mut pedal(&[(MODE, 0.0), (CONTROL, 1.0)]), f);
        assert!(near(n, f), "normal: {n}");
        let d = dominant(&mut pedal(&[(MODE, 1.0), (CONTROL, 1.0)]), f);
        assert!(near(d, f / 2.0), "octave down: {d}");
        let u = dominant(&mut pedal(&[(MODE, 2.0), (CONTROL, 1.0)]), f);
        assert!(near(u, f * 2.0), "octave up: {u}");
        let bent = dominant(&mut pedal(&[(MODE, 0.0), (CONTROL, 0.5)]), f);
        assert!(
            near(bent, f / 2.0),
            "normal at half control bends an octave down: {bent}"
        );
    }

    #[test]
    fn silence_stays_silent() {
        let mut p = pedal(&[(MODE, 2.0)]);
        let mut buf = vec![0.0f32; 9_600];
        p.process(&mut buf);
        assert!(buf.iter().all(|v| v.abs() < 1e-6));
    }

    #[test]
    fn arpeggiator_changes_pitch_over_time() {
        let mut p = pedal(&[(MODE, 3.0), (CONTROL, 0.6)]);
        let mut buf: Vec<f32> = (0..48_000)
            .map(|i| 0.4 * (2.0 * PI * 220.0 * i as f32 / SR).sin())
            .collect();
        p.process(&mut buf);
        assert!(p.arp_step != 0 || p.arp_phase > 0.0);
        // Zero-crossing rate differs between the first and a later slice.
        let zc = |s: &[f32]| s.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        let slices: Vec<usize> = (0..8)
            .map(|k| zc(&buf[k * 6_000..k * 6_000 + 2_000]))
            .collect();
        let (min, max) = (slices.iter().min().unwrap(), slices.iter().max().unwrap());
        assert!(*max > *min * 3 / 2, "zero crossings per slice {slices:?}");
    }

    #[test]
    fn output_is_band_limited_and_warm() {
        // Energy above 10 kHz is small compared with the fundamental region.
        let mut p = pedal(&[]);
        let n = 1 << 14;
        let mut buf: Vec<f32> = (0..n)
            .map(|i| 0.4 * (2.0 * PI * 440.0 * i as f32 / SR).sin())
            .collect();
        p.process(&mut buf);
        let tail = &buf[n / 2..];
        let band = |lo: f32, hi: f32| {
            let mut e = 0.0;
            let mut f = lo;
            while f < hi {
                let (mut re, mut im) = (0.0f32, 0.0f32);
                for (i, v) in tail.iter().enumerate() {
                    let ph = 2.0 * PI * f * i as f32 / SR;
                    re += v * ph.cos();
                    im += v * ph.sin();
                }
                e += re * re + im * im;
                f += 50.0;
            }
            e
        };
        let low = band(300.0, 2_000.0);
        let high = band(10_000.0, 20_000.0);
        assert!(high < low * 1e-3, "high/low energy {}", high / low);
    }
}
