// SPDX-License-Identifier: GPL-3.0-or-later
//! Velvet Amp: a clean American tube combo of the mid-sixties "black panel"
//! kind, with a speaker cabinet. Put it last on the board to hear the pedals
//! the way they sound through a real amp.
//!
//! Signal path, modelled stage by stage:
//!
//! 1. **First preamp triode** (12AX7 half): a little even-harmonic warmth,
//!    almost never clips.
//! 2. **Tone stack**: the passive treble / middle / bass network from
//!    component values (see [`npl_dsp::ToneStack`]), with its natural mid scoop.
//! 3. **Volume pot** (audio taper) and the **bright cap**, whose treble lift
//!    fades as the volume goes up, just like the real circuit.
//! 4. **Second triode**: where the amp starts to break up past ~5 on the dial.
//!    Asymmetric, so it adds even harmonics before it compresses.
//! 5. **Push-pull power stage** with a rectifier/supply **sag** model: playing
//!    harder pulls the supply down, so the amp compresses and "blooms".
//!    Stages 4 and 5 run 2x oversampled.
//! 6. **Output transformer** band-limiting, then the **speaker cabinet**
//!    (1x12 or 2x12 open back, or direct out).
//!
//! In stereo, each side runs through its own identical amp (a "wet/dry"
//! two-amp rig), so stereo pedals before it keep their width.

use crate::{
    ParamDescriptor, Pedal, PedalDescriptor, Unit, ValueDisplay, choice, clamp_param, param, switch,
};
use npl_dsp::{
    Biquad, DcBlocker, OnePoleHighpass, OnePoleLowpass, Oversampler2x, Smoother, ToneStack,
    ToneStackParts,
    util::{db_to_gain, sanitize},
};

const VOLUME: usize = 0;
const TREBLE: usize = 1;
const MIDDLE: usize = 2;
const BASS: usize = 3;
const BRIGHT: usize = 4;
const OUTPUT: usize = 5;
const SPEAKER: usize = 6;

const SPEAKERS: &[&str] = &["1x12 Open Back", "2x12 Open Back", "Direct (no cabinet)"];

const fn dial(id: &'static str, name: &'static str, default: f32) -> ParamDescriptor {
    ParamDescriptor {
        id,
        name,
        min: 0.0,
        max: 10.0,
        default,
        unit: Unit::Normalized,
        group: "",
        options: &[],
        // Printed like the real knobs: 1 fully counter-clockwise, 10 fully clockwise.
        display: ValueDisplay::Dial {
            from: 1.0,
            to: 10.0,
        },
    }
}

pub(crate) static DESCRIPTOR: PedalDescriptor = PedalDescriptor {
    id: "velvet-amp",
    name: "Velvet Amp",
    description: "Clean sixties American tube combo with speaker cabinet. Breaks up past 5, blooms when you dig in.",
    params: &[
        dial("volume", "Volume", 4.0),
        dial("treble", "Treble", 6.0),
        dial("middle", "Middle", 5.0),
        dial("bass", "Bass", 4.5),
        switch("bright", "Bright", false, ""),
        param("output", "Output", -24.0, 12.0, 0.0, Unit::Decibels),
        choice("speaker", "Speaker", SPEAKERS, 0),
    ],
    indicators: &[],
    presets_by: None,
};

/// Gain of the stages after the volume pot, before the second triode.
const DRIVE: f32 = 190.0;
/// Level into the power stage.
const POWER_DRIVE: f32 = 0.55;
/// How strongly the supply sags under load.
const SAG_AMOUNT: f32 = 0.45;
/// Output level compensation: `MAKEUP_C / sqrt(MAKEUP_A + volume gain)`.
/// Keeps loudness roughly even across the Volume dial (about -10 dB at 2,
/// unity around 4..6, +2 dB at 10), so Volume mostly sets how hard the amp
/// is driven and Output sets how loud it is: friendlier on headphones than
/// a real amp, which gets much louder as it gets dirtier.
const MAKEUP_A: f32 = 0.0737;
const MAKEUP_C: f32 = 1.16 * 0.42;
const CONTROL_INTERVAL: u32 = 32;
const CAB_SECTIONS: usize = 8;

/// A 12AX7 gain stage's transfer curve, in normalised volts: grid current
/// squashes positive swings early and hard, cutoff limits negative swings
/// later and softer. The asymmetry is where the warmth (2nd harmonic) comes from.
#[inline]
fn triode(v: f32) -> f32 {
    if v >= 0.0 {
        v / (1.0 + v * v).sqrt()
    } else {
        -1.6 * (-v / 1.6).tanh()
    }
}

/// Push-pull output stage: symmetric (odd harmonics), rounder knee than a diode.
#[inline]
fn power_stage(v: f32) -> f32 {
    let a = v.abs();
    v / (1.0 + a.powf(2.5)).powf(0.4)
}

/// Speaker cabinet as a chain of biquads.
fn cabinet(sample_rate: f32, kind: usize) -> [Biquad; CAB_SECTIONS] {
    let sr = sample_rate;
    match kind {
        // Single 12" in an open-back combo: tight lows, forward upper mids.
        0 => [
            Biquad::highpass(sr, 75.0, 0.8),
            Biquad::peaking(sr, 110.0, 1.2, 3.0),
            Biquad::peaking(sr, 450.0, 1.0, -2.5),
            Biquad::peaking(sr, 2_200.0, 1.5, 3.5),
            Biquad::peaking(sr, 3_800.0, 3.0, 2.0),
            Biquad::lowpass(sr, 4_800.0, 0.8),
            Biquad::lowpass(sr, 6_500.0, 0.6),
            Biquad::peaking(sr, 8_500.0, 0.8, -8.0),
        ],
        // Two 12"s: more low-end thump, slightly darker top.
        1 => [
            Biquad::highpass(sr, 65.0, 0.9),
            Biquad::peaking(sr, 100.0, 1.4, 4.5),
            Biquad::peaking(sr, 400.0, 1.0, -2.0),
            Biquad::peaking(sr, 1_800.0, 1.2, 2.5),
            Biquad::peaking(sr, 3_200.0, 2.5, 2.5),
            Biquad::lowpass(sr, 4_500.0, 0.8),
            Biquad::lowpass(sr, 6_200.0, 0.6),
            Biquad::peaking(sr, 8_000.0, 0.8, -8.0),
        ],
        _ => [Biquad::default(); CAB_SECTIONS],
    }
}

/// One complete amp (one per stereo side).
#[derive(Debug, Clone)]
struct AmpChannel {
    input_hp: OnePoleHighpass,
    v1_dc: DcBlocker,
    stack: ToneStack,
    bright: Biquad,
    os: Oversampler2x,
    v2_dc: f32,
    sag: f32,
    xfmr_hp: OnePoleHighpass,
    xfmr_lp: OnePoleLowpass,
    cab: [Biquad; CAB_SECTIONS],
}

impl AmpChannel {
    fn new() -> Self {
        Self {
            input_hp: OnePoleHighpass::new(48_000.0, 20.0),
            v1_dc: DcBlocker::new(48_000.0),
            stack: ToneStack::new(ToneStackParts::BLACK_PANEL),
            bright: Biquad::default(),
            os: Oversampler2x::new(),
            v2_dc: 0.0,
            sag: 0.0,
            xfmr_hp: OnePoleHighpass::new(48_000.0, 60.0),
            xfmr_lp: OnePoleLowpass::new(48_000.0, 10_000.0),
            cab: [Biquad::default(); CAB_SECTIONS],
        }
    }

    fn prepare(&mut self, sr: f32) {
        self.input_hp.prepare(sr);
        self.v1_dc.prepare(sr);
        self.stack.prepare(sr);
        self.xfmr_hp.prepare(sr);
        self.xfmr_lp.prepare(sr);
        self.reset();
    }

    fn reset(&mut self) {
        self.input_hp.reset();
        self.v1_dc.reset();
        self.stack.reset();
        self.bright.reset();
        self.os.reset();
        self.v2_dc = 0.0;
        self.sag = 0.0;
        self.xfmr_hp.reset();
        self.xfmr_lp.reset();
        for b in &mut self.cab {
            b.reset();
        }
    }

    /// One sample through the whole amp.
    #[inline]
    fn tick(&mut self, x: f32, k: &Coeffs) -> f32 {
        // V1a: gentle, mostly clean, a touch of 2nd harmonic.
        let x = self.input_hp.tick(x);
        let s1 = self.v1_dc.tick(triode(x * 1.5) / 1.5);
        // Tone stack, volume pot, bright cap.
        let s2 = self.stack.tick(s1) * k.volume;
        let s3 = if k.bright_on {
            self.bright.tick(s2)
        } else {
            s2
        };
        let drive = s3 * DRIVE;

        // V1b + power stage, oversampled.
        let (dc_coef, sag_att, sag_rel) = (k.dc_coef, k.sag_att, k.sag_rel);
        let mut v2_dc = self.v2_dc;
        let mut sag = self.sag;
        let y = self.os.process(drive, |v| {
            let t = triode(v);
            // Coupling cap after the triode removes the DC its asymmetry makes.
            v2_dc += dc_coef * (t - v2_dc);
            let t = t - v2_dc;
            // Supply sag: heavy playing lowers the drive into the power stage.
            let p = power_stage(t * POWER_DRIVE / (1.0 + SAG_AMOUNT * sag));
            let load = p.abs();
            let c = if load > sag { sag_att } else { sag_rel };
            sag += c * (load - sag);
            p
        });
        self.v2_dc = sanitize(v2_dc);
        self.sag = sanitize(sag);

        // Output transformer and speaker.
        let mut y = self.xfmr_lp.tick(self.xfmr_hp.tick(y));
        for b in &mut self.cab {
            y = b.tick(y);
        }
        sanitize(y)
    }
}

/// Per-block coefficients shared by both channels.
#[derive(Debug, Clone, Copy)]
struct Coeffs {
    volume: f32,
    makeup: f32,
    bright_on: bool,
    dc_coef: f32,
    sag_att: f32,
    sag_rel: f32,
}

#[derive(Debug)]
pub struct VelvetAmp {
    sample_rate: f32,
    ch: [AmpChannel; 2],
    volume: Smoother,
    treble: Smoother,
    middle: Smoother,
    bass: Smoother,
    output: Smoother,
    bright: bool,
    speaker: usize,
    coeffs: Coeffs,
    control_counter: u32,
}

impl VelvetAmp {
    pub fn new() -> Self {
        let mut a = Self {
            sample_rate: 48_000.0,
            ch: [AmpChannel::new(), AmpChannel::new()],
            volume: Smoother::new(0.4, 30.0),
            treble: Smoother::new(0.6, 30.0),
            middle: Smoother::new(0.5, 30.0),
            bass: Smoother::new(0.45, 30.0),
            output: Smoother::new(1.0, 20.0),
            bright: false,
            speaker: 0,
            coeffs: Coeffs {
                volume: 0.0,
                makeup: 1.0,
                bright_on: false,
                dc_coef: 0.0,
                sag_att: 0.0,
                sag_rel: 0.0,
            },
            control_counter: 0,
        };
        for (i, d) in DESCRIPTOR.params.iter().enumerate() {
            a.set_param(i, d.default);
        }
        a.prepare(48_000.0, 128);
        a
    }

    /// Volume pot: audio taper, 0..1 knob -> 0..1 gain.
    fn volume_taper(v: f32) -> f32 {
        (10f32.powf(2.0 * v) - 1.0) / 99.0
    }

    fn update_control(&mut self) {
        let vol = self.volume.value();
        self.coeffs.volume = Self::volume_taper(vol);
        self.coeffs.makeup = MAKEUP_C / (MAKEUP_A + self.coeffs.volume).sqrt();
        self.coeffs.bright_on = self.bright;
        let (t, m, b) = (self.treble.value(), self.middle.value(), self.bass.value());
        // The bright cap bypasses the volume pot's top: lots of sparkle at
        // low volume, almost none when the pot is wide open.
        let bright = Biquad::high_shelf(self.sample_rate, 2_500.0, 9.0 * (1.0 - vol).powi(2));
        for c in &mut self.ch {
            c.stack.set(t, m, b);
            c.bright.set_coeffs_from(&bright);
        }
    }

    fn rebuild_cabinet(&mut self) {
        let cab = cabinet(self.sample_rate, self.speaker);
        for c in &mut self.ch {
            c.cab = cab;
        }
    }

    #[inline]
    fn tick_smoothers(&mut self) -> f32 {
        if self.control_counter == 0 {
            self.update_control();
        }
        self.control_counter = (self.control_counter + 1) % CONTROL_INTERVAL;
        self.volume.tick();
        self.treble.tick();
        self.middle.tick();
        self.bass.tick();
        self.output.tick() * self.coeffs.makeup
    }
}

impl Default for VelvetAmp {
    fn default() -> Self {
        Self::new()
    }
}

impl Pedal for VelvetAmp {
    fn descriptor(&self) -> &'static PedalDescriptor {
        &DESCRIPTOR
    }

    fn prepare(&mut self, sample_rate: f32, _max_block: usize) {
        self.sample_rate = sample_rate;
        for c in &mut self.ch {
            c.prepare(sample_rate);
        }
        for s in [
            &mut self.volume,
            &mut self.treble,
            &mut self.middle,
            &mut self.bass,
            &mut self.output,
        ] {
            s.prepare(sample_rate);
        }
        // Oversampled rate for the stage time constants.
        let os_rate = 2.0 * sample_rate;
        let coef = |ms: f32| 1.0 - (-1.0 / (ms * 0.001 * os_rate)).exp();
        self.coeffs.dc_coef = 1.0 - (-2.0 * core::f32::consts::PI * 10.0 / os_rate).exp();
        self.coeffs.sag_att = coef(12.0);
        self.coeffs.sag_rel = coef(180.0);
        self.rebuild_cabinet();
        self.control_counter = 0;
        self.update_control();
    }

    fn reset(&mut self) {
        for s in [
            &mut self.volume,
            &mut self.treble,
            &mut self.middle,
            &mut self.bass,
            &mut self.output,
        ] {
            let t = s.target();
            s.snap(t);
        }
        for c in &mut self.ch {
            c.reset();
        }
        self.control_counter = 0;
        self.update_control();
    }

    fn set_param(&mut self, index: usize, value: f32) {
        let Some(d) = DESCRIPTOR.params.get(index) else {
            return;
        };
        let v = clamp_param(d, value);
        match index {
            VOLUME => self.volume.set_target(v / 10.0),
            TREBLE => self.treble.set_target(v / 10.0),
            MIDDLE => self.middle.set_target(v / 10.0),
            BASS => self.bass.set_target(v / 10.0),
            BRIGHT => self.bright = v >= 0.5,
            OUTPUT => self.output.set_target(db_to_gain(v)),
            SPEAKER => {
                let s = v.round() as usize;
                if s != self.speaker {
                    self.speaker = s;
                    self.rebuild_cabinet();
                }
            }
            _ => {}
        }
    }

    fn process(&mut self, buf: &mut [f32]) {
        for x in buf.iter_mut() {
            let out = self.tick_smoothers();
            let k = self.coeffs;
            *x = self.ch[0].tick(*x, &k) * out;
        }
    }

    fn process_stereo(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let out = self.tick_smoothers();
            let k = self.coeffs;
            *l = self.ch[0].tick(*l, &k) * out;
            *r = self.ch[1].tick(*r, &k) * out;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::f32::consts::PI;

    const SR: f32 = 48_000.0;

    fn amp(settings: &[(usize, f32)]) -> VelvetAmp {
        let mut a = VelvetAmp::new();
        a.prepare(SR, 128);
        for &(i, v) in settings {
            a.set_param(i, v);
        }
        a.reset();
        a
    }

    /// Output of a sine through the amp: (rms, harmonic distortion ratio).
    fn sine_through(a: &mut VelvetAmp, freq: f32, level: f32) -> (f32, f32) {
        let n = 48_000;
        let mut buf: Vec<f32> = (0..n)
            .map(|i| level * (2.0 * PI * freq * i as f32 / SR).sin())
            .collect();
        a.process(&mut buf);
        let tail = &buf[n / 2..];
        let rms = (tail.iter().map(|v| v * v).sum::<f32>() / tail.len() as f32).sqrt();
        // Fundamental via correlation.
        let (mut re, mut im) = (0.0f32, 0.0f32);
        for (i, v) in tail.iter().enumerate() {
            let ph = 2.0 * PI * freq * (i + n / 2) as f32 / SR;
            re += v * ph.cos();
            im += v * ph.sin();
        }
        let fund_rms = (re * re + im * im).sqrt() * 2.0 / tail.len() as f32 / 2f32.sqrt();
        let thd = ((rms * rms - fund_rms * fund_rms).max(0.0)).sqrt() / fund_rms.max(1e-9);
        (rms, thd)
    }

    #[test]
    #[ignore]
    fn print_gain_curve() {
        for v in [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0] {
            let (rms, thd) = sine_through(&mut amp(&[(VOLUME, v)]), 220.0, 0.25);
            let mut a = amp(&[(VOLUME, v)]);
            let mut b: Vec<f32> = (0..48_000)
                .map(|i| 0.6 * (2.0 * PI * 110.0 * i as f32 / SR).sin())
                .collect();
            a.process(&mut b);
            let pk = b.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            println!(
                "vol {v}: {:.1} dB, thd {:.3}, peak(0.6 in) {pk:.2}",
                20.0 * (rms / 0.1768).log10(),
                thd
            );
        }
    }

    #[test]
    fn clean_at_low_volume_breaks_up_when_turned_up() {
        let (_, clean) = sine_through(&mut amp(&[(VOLUME, 3.0)]), 220.0, 0.25);
        let (_, dirty) = sine_through(&mut amp(&[(VOLUME, 9.0)]), 220.0, 0.25);
        assert!(clean < 0.05, "volume 3 should be clean, THD {clean}");
        assert!(dirty > 0.15, "volume 9 should break up, THD {dirty}");
    }

    #[test]
    fn default_settings_are_near_unity() {
        let (rms, _) = sine_through(&mut amp(&[]), 220.0, 0.25);
        let db = 20.0 * (rms / (0.25 / 2f32.sqrt())).log10();
        assert!(db.abs() < 6.0, "default gain {db:.1} dB");
    }

    #[test]
    fn cabinet_rolls_off_fizz() {
        let (low, _) = sine_through(&mut amp(&[(VOLUME, 3.0)]), 1_000.0, 0.1);
        let (high, _) = sine_through(&mut amp(&[(VOLUME, 3.0)]), 9_000.0, 0.1);
        assert!(
            high < low * 0.1,
            "9 kHz should be >20 dB down: {low} vs {high}"
        );
        let (direct, _) = sine_through(&mut amp(&[(VOLUME, 3.0), (SPEAKER, 2.0)]), 9_000.0, 0.1);
        assert!(direct > high * 3.0, "direct out keeps the top end");
    }

    #[test]
    fn stereo_sides_are_independent() {
        let mut a = amp(&[]);
        let mut l: Vec<f32> = (0..4_800).map(|i| 0.3 * (i as f32 * 0.05).sin()).collect();
        let mut r = vec![0.0f32; 4_800];
        a.process_stereo(&mut l, &mut r);
        assert!(r.iter().all(|v| v.abs() < 1e-6));
        assert!(l.iter().any(|v| v.abs() > 0.01));
    }
}
