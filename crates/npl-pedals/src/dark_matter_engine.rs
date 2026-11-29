// SPDX-License-Identifier: GPL-3.0-or-later
//! Dark Matter Engine: modulated lo-fi delay -> pitch-shifted space reverb ->
//! destruction fuzz, each section with its own on/off switch.
//!
//! Inspired by three-in-one delay/reverb/fuzz boxes built around a PT2399
//! delay chip, an FV-1 reverb chip and a fuzz circuit. Behavioural model:
//!
//! ```text
//!  in -> [ Delay ] -> [ Reverb ] -> [ Fuzz ] -> out      (fixed order)
//!
//!  Delay:  dry + mix * repeats; repeats darken as Time grows (like the chip's
//!          clock slowing down), two LFOs (sine = Speed, triangle = fixed
//!          "trimmer") wobble the time, Feedback > 100% self-oscillates
//!          (soft-saturated so it screams instead of exploding).
//!  Reverb: big modulated FDN tail, Echo = decay time up to 15 s,
//!          Radiancy = how much pitch-shifted tail is fed back (shimmer),
//!          Pitch = the shimmer interval, up to a fifth.
//!  Fuzz:   fixed, very high gain, hard asymmetric clipping (2x oversampled);
//!          Disintegrate = output level (it is loud).
//! ```

use crate::{ParamDescriptor, Pedal, PedalDescriptor, Unit, ValueDisplay, clamp_param, switch};
use npl_dsp::{
    DcBlocker, DelayLine, Lfo, OnePoleHighpass, OnePoleLowpass, Oversampler2x, Smoother,
    SpaceReverb, Wave,
    shaper::asym_clip,
    util::{db_to_gain, map_log, sanitize},
};

// Parameter indices (order = descriptor order).
const DELAY_ON: usize = 0;
const DELAY_MIX: usize = 1;
const DELAY_TIME: usize = 2;
const DELAY_FEEDBACK: usize = 3;
const DELAY_SPEED: usize = 4;
const DELAY_MOD: usize = 5;
const REVERB_ON: usize = 6;
const REVERB_MIX: usize = 7;
const REVERB_ECHO: usize = 8;
const REVERB_RADIANCY: usize = 9;
const REVERB_PITCH: usize = 10;
const FUZZ_ON: usize = 11;
const FUZZ_LEVEL: usize = 12;

const fn p(
    id: &'static str,
    name: &'static str,
    min: f32,
    max: f32,
    default: f32,
    unit: Unit,
    group: &'static str,
) -> ParamDescriptor {
    ParamDescriptor {
        id,
        name,
        min,
        max,
        default,
        unit,
        group,
        options: &[],
        display: ValueDisplay::Auto,
    }
}

pub(crate) static DESCRIPTOR: PedalDescriptor = PedalDescriptor {
    id: "dark-matter-engine",
    name: "Dark Matter Engine",
    description: "Wobbly lo-fi delay into a shimmering space reverb into a destructive fuzz.",
    params: &[
        switch("delay_on", "Delay", true, "Delay"),
        p(
            "delay_mix",
            "Mix",
            0.0,
            1.0,
            0.45,
            Unit::Normalized,
            "Delay",
        ),
        p(
            "delay_time",
            "Time",
            20.0,
            1000.0,
            380.0,
            Unit::Milliseconds,
            "Delay",
        ),
        p(
            "delay_feedback",
            "Feedback",
            0.0,
            1.15,
            0.45,
            Unit::Normalized,
            "Delay",
        ),
        p("delay_speed", "Speed", 0.1, 20.0, 0.8, Unit::Hertz, "Delay"),
        p(
            "delay_mod",
            "Modulation",
            0.0,
            1.0,
            0.25,
            Unit::Normalized,
            "Delay",
        ),
        switch("reverb_on", "Reverb", true, "Reverb"),
        p(
            "reverb_mix",
            "Mix",
            0.0,
            1.0,
            0.35,
            Unit::Normalized,
            "Reverb",
        ),
        p(
            "reverb_echo",
            "Echo",
            0.5,
            15.0,
            4.0,
            Unit::Seconds,
            "Reverb",
        ),
        p(
            "reverb_radiancy",
            "Radiancy",
            0.0,
            1.0,
            0.3,
            Unit::Normalized,
            "Reverb",
        ),
        p(
            "reverb_pitch",
            "Pitch",
            0.0,
            7.0,
            7.0,
            Unit::Semitones,
            "Reverb",
        ),
        switch("fuzz_on", "Fuzz", false, "Fuzz"),
        p(
            "fuzz_level",
            "Disintegrate",
            -48.0,
            0.0,
            -24.0,
            Unit::Decibels,
            "Fuzz",
        ),
    ],
    indicators: &[],
    presets_by: None,
};

/// Fixed rate of the delay's second (triangle) LFO, the hardware's internal trimmer.
const TRIANGLE_HZ: f32 = 0.37;
/// Crossfade time when a section is switched on or off.
const SECTION_FADE_MS: f32 = 10.0;

/// Tiny xorshift noise source (deterministic, allocation-free).
#[derive(Debug, Clone)]
struct Noise(u32);
impl Noise {
    #[inline]
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

#[derive(Debug)]
pub struct DarkMatterEngine {
    sample_rate: f32,
    // Section on/off crossfades.
    delay_on: Smoother,
    reverb_on: Smoother,
    fuzz_on: Smoother,
    // Delay
    line: DelayLine,
    lfo_sine: Lfo,
    lfo_tri: Lfo,
    repeat_lp: OnePoleLowpass,
    repeat_hp: OnePoleHighpass,
    delay_mix: Smoother,
    delay_time: Smoother,
    delay_feedback: Smoother,
    delay_mod: Smoother,
    noise: Noise,
    // Reverb
    reverb: SpaceReverb,
    reverb_mix: Smoother,
    reverb_echo: f32,
    reverb_radiancy: f32,
    reverb_pitch: f32,
    reverb_dirty: bool,
    // Fuzz
    fuzz_hp: OnePoleHighpass,
    fuzz_os: Oversampler2x,
    fuzz_tone: OnePoleLowpass,
    fuzz_dc: DcBlocker,
    fuzz_level: Smoother,
}

impl DarkMatterEngine {
    pub fn new() -> Self {
        let mut s = Self {
            sample_rate: 48_000.0,
            delay_on: Smoother::new(1.0, SECTION_FADE_MS),
            reverb_on: Smoother::new(1.0, SECTION_FADE_MS),
            fuzz_on: Smoother::new(0.0, SECTION_FADE_MS),
            line: DelayLine::default(),
            lfo_sine: Lfo::new(Wave::Sine),
            lfo_tri: Lfo::new(Wave::Triangle),
            repeat_lp: OnePoleLowpass::default(),
            repeat_hp: OnePoleHighpass::default(),
            delay_mix: Smoother::new(0.0, 20.0),
            // Slow glide: turning Time bends the pitch of the repeats, like the chip.
            delay_time: Smoother::new(0.0, 150.0),
            delay_feedback: Smoother::new(0.0, 20.0),
            delay_mod: Smoother::new(0.0, 20.0),
            noise: Noise(0x2399),
            reverb: SpaceReverb::default(),
            reverb_mix: Smoother::new(0.0, 20.0),
            reverb_echo: 4.0,
            reverb_radiancy: 0.3,
            reverb_pitch: 7.0,
            reverb_dirty: true,
            fuzz_hp: OnePoleHighpass::default(),
            fuzz_os: Oversampler2x::new(),
            fuzz_tone: OnePoleLowpass::default(),
            fuzz_dc: DcBlocker::default(),
            fuzz_level: Smoother::new(0.0, 20.0),
        };
        for (i, d) in DESCRIPTOR.params.iter().enumerate() {
            s.set_param(i, d.default);
        }
        s.prepare(48_000.0, 128);
        s.reset();
        s
    }

    #[inline]
    fn process_delay(&mut self, x: f32) -> f32 {
        let mix = self.delay_mix.tick();
        let time_ms = self.delay_time.tick();
        let feedback = self.delay_feedback.tick();
        let modulation = self.delay_mod.tick();

        // Two LFOs wobble the delay time; depth grows with the delay time.
        let wobble = 0.7 * self.lfo_sine.tick() + 0.3 * self.lfo_tri.tick();
        let depth_ms = modulation * (0.4 + 0.012 * time_ms);
        let delay = (time_ms + depth_ms * wobble) * 0.001 * self.sample_rate;

        let wet = self.line.read(delay);

        // Repeats get darker at long times (slower chip clock). The chip's
        // companding noise rides on the signal, so the hiss follows the repeats.
        let t = ((time_ms - 20.0) / 980.0).clamp(0.0, 1.0);
        self.repeat_lp
            .set_cutoff(map_log(1.0 - t, 2_200.0, 9_000.0));
        let hiss = self.noise.next() * wet.abs() * 0.02 * (0.3 + t);
        let fb = self.repeat_hp.tick(self.repeat_lp.tick(wet)) + hiss;
        // Soft saturation in the loop: >100% feedback screams but stays bounded.
        let into_line = x + 1.2 * (feedback * fb / 1.2).tanh();
        self.line.write(sanitize(into_line));

        x + mix * wet
    }

    #[inline]
    fn process_reverb(&mut self, x: f32) -> f32 {
        let mix = self.reverb_mix.tick();
        x + mix * self.reverb.tick(x)
    }

    #[inline]
    fn process_fuzz(&mut self, x: f32) -> f32 {
        let level = self.fuzz_level.tick();
        let y = self.fuzz_hp.tick(x);
        let y = self.fuzz_os.process(y, |u| {
            // Two brutal stages: ~+50 dB into asymmetric clipping, then hard clip.
            let s1 = asym_clip(u * 300.0, 0.6);
            (s1 * 4.0 + 0.2).clamp(-1.0, 1.0)
        });
        self.fuzz_dc.tick(self.fuzz_tone.tick(y)) * level
    }

    fn update_reverb(&mut self) {
        self.reverb.set_decay(self.reverb_echo);
        // "Radiancy": more shimmer feedback and a slightly brighter tank.
        self.reverb.set_shimmer(self.reverb_radiancy);
        self.reverb.set_damping(0.35 - 0.2 * self.reverb_radiancy);
        self.reverb.set_shimmer_pitch(self.reverb_pitch);
        self.reverb_dirty = false;
    }
}

impl Default for DarkMatterEngine {
    fn default() -> Self {
        Self::new()
    }
}

/// Run a section through its on/off crossfade. Fully off sections are skipped.
macro_rules! section {
    ($self:ident, $switch:ident, $x:expr, $process:ident) => {{
        let x = $x;
        let on = $self.$switch.tick();
        if on <= 0.0 && $self.$switch.target() == 0.0 {
            x
        } else if on >= 1.0 {
            $self.$process(x)
        } else {
            let wet = $self.$process(x);
            x + on * (wet - x)
        }
    }};
}

impl Pedal for DarkMatterEngine {
    fn descriptor(&self) -> &'static PedalDescriptor {
        &DESCRIPTOR
    }

    fn prepare(&mut self, sample_rate: f32, _max_block: usize) {
        self.sample_rate = sample_rate;
        for s in [
            &mut self.delay_on,
            &mut self.reverb_on,
            &mut self.fuzz_on,
            &mut self.delay_mix,
            &mut self.delay_time,
            &mut self.delay_feedback,
            &mut self.delay_mod,
            &mut self.reverb_mix,
            &mut self.fuzz_level,
        ] {
            s.prepare(sample_rate);
        }
        // 1 s maximum time plus modulation headroom.
        self.line.allocate((1.1 * sample_rate) as usize);
        self.lfo_sine.prepare(sample_rate);
        self.lfo_tri.prepare(sample_rate);
        self.lfo_tri.set_rate(TRIANGLE_HZ);
        self.repeat_lp.prepare(sample_rate);
        self.repeat_hp.prepare(sample_rate);
        self.repeat_hp.set_cutoff(90.0);
        self.reverb.prepare(sample_rate);
        self.reverb_dirty = true;
        self.fuzz_hp.prepare(sample_rate);
        self.fuzz_hp.set_cutoff(120.0);
        self.fuzz_tone.prepare(sample_rate);
        self.fuzz_tone.set_cutoff(5_000.0);
        self.fuzz_dc.prepare(sample_rate);
        self.update_reverb();
    }

    fn reset(&mut self) {
        for s in [
            &mut self.delay_on,
            &mut self.reverb_on,
            &mut self.fuzz_on,
            &mut self.delay_mix,
            &mut self.delay_time,
            &mut self.delay_feedback,
            &mut self.delay_mod,
            &mut self.reverb_mix,
            &mut self.fuzz_level,
        ] {
            let t = s.target();
            s.snap(t);
        }
        self.line.reset();
        self.lfo_sine.reset();
        self.lfo_tri.reset();
        self.repeat_lp.reset();
        self.repeat_hp.reset();
        self.reverb.reset();
        self.fuzz_hp.reset();
        self.fuzz_os.reset();
        self.fuzz_tone.reset();
        self.fuzz_dc.reset();
    }

    fn set_param(&mut self, index: usize, value: f32) {
        let Some(d) = DESCRIPTOR.params.get(index) else {
            return;
        };
        let v = clamp_param(d, value);
        let on = if v >= 0.5 { 1.0 } else { 0.0 };
        match index {
            DELAY_ON => self.delay_on.set_target(on),
            DELAY_MIX => self.delay_mix.set_target(v),
            DELAY_TIME => self.delay_time.set_target(v),
            DELAY_FEEDBACK => self.delay_feedback.set_target(v),
            DELAY_SPEED => self.lfo_sine.set_rate(v),
            DELAY_MOD => self.delay_mod.set_target(v),
            REVERB_ON => self.reverb_on.set_target(on),
            REVERB_MIX => self.reverb_mix.set_target(v),
            REVERB_ECHO => {
                self.reverb_echo = v;
                self.reverb_dirty = true;
            }
            REVERB_RADIANCY => {
                self.reverb_radiancy = v;
                self.reverb_dirty = true;
            }
            REVERB_PITCH => {
                self.reverb_pitch = v;
                self.reverb_dirty = true;
            }
            FUZZ_ON => self.fuzz_on.set_target(on),
            FUZZ_LEVEL => self.fuzz_level.set_target(db_to_gain(v)),
            _ => {}
        }
    }

    fn process(&mut self, buf: &mut [f32]) {
        if self.reverb_dirty {
            // A few powf() calls per block, never per sample.
            self.update_reverb();
        }
        for x in buf.iter_mut() {
            let y = section!(self, delay_on, *x, process_delay);
            let y = section!(self, reverb_on, y, process_reverb);
            let y = section!(self, fuzz_on, y, process_fuzz);
            *x = y;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::f32::consts::PI;

    const SR: f32 = 48_000.0;

    fn engine(settings: &[(usize, f32)]) -> DarkMatterEngine {
        let mut e = DarkMatterEngine::new();
        e.prepare(SR, 128);
        for &(i, v) in settings {
            e.set_param(i, v);
        }
        e.reset();
        e
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    #[test]
    fn all_sections_off_is_transparent() {
        let mut e = engine(&[(DELAY_ON, 0.0), (REVERB_ON, 0.0), (FUZZ_ON, 0.0)]);
        let input: Vec<f32> = (0..4_800)
            .map(|i| (2.0 * PI * 220.0 * i as f32 / SR).sin() * 0.3)
            .collect();
        let mut y = input.clone();
        e.process(&mut y);
        assert!(y.iter().zip(&input).all(|(a, b)| (a - b).abs() < 1e-6));
    }

    #[test]
    fn delay_repeats_at_the_set_time() {
        let mut e = engine(&[
            (REVERB_ON, 0.0),
            (DELAY_MOD, 0.0),
            (DELAY_TIME, 250.0),
            (DELAY_MIX, 1.0),
            (DELAY_FEEDBACK, 0.0),
        ]);
        let mut y = vec![0.0f32; 24_000];
        y[0] = 1.0;
        e.process(&mut y);
        let echo = y[1..]
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
            .unwrap()
            .0
            + 1;
        let expected = (0.25 * SR) as usize;
        assert!(
            echo.abs_diff(expected) < 30,
            "echo at {echo}, expected {expected}"
        );
    }

    #[test]
    fn self_oscillating_delay_stays_bounded() {
        let mut e = engine(&[
            (REVERB_ON, 0.0),
            (DELAY_FEEDBACK, 1.15),
            (DELAY_TIME, 120.0),
            (DELAY_MIX, 1.0),
        ]);
        let mut y = vec![0.0f32; 48_000 * 5];
        y[..480]
            .iter_mut()
            .enumerate()
            .for_each(|(i, v)| *v = (i as f32 * 0.1).sin());
        e.process(&mut y);
        let tail = &y[48_000 * 4..];
        assert!(rms(tail) > 0.01, "should keep oscillating");
        assert!(tail.iter().all(|v| v.is_finite() && v.abs() < 5.0));
    }

    #[test]
    fn reverb_echo_controls_tail_length() {
        let tail = |echo: f32| {
            let mut e = engine(&[
                (DELAY_ON, 0.0),
                (REVERB_MIX, 1.0),
                (REVERB_RADIANCY, 0.0),
                (REVERB_ECHO, echo),
            ]);
            let mut y = vec![0.0f32; 48_000 * 4];
            y[0] = 1.0;
            e.process(&mut y);
            rms(&y[48_000 * 3..])
        };
        assert!(tail(12.0) > 10.0 * tail(1.0));
    }

    #[test]
    fn fuzz_is_loud_and_level_controls_it() {
        let run = |level: f32| {
            let mut e = engine(&[
                (DELAY_ON, 0.0),
                (REVERB_ON, 0.0),
                (FUZZ_ON, 1.0),
                (FUZZ_LEVEL, level),
            ]);
            let mut y: Vec<f32> = (0..9_600)
                .map(|i| (2.0 * PI * 110.0 * i as f32 / SR).sin() * 0.05)
                .collect();
            e.process(&mut y);
            rms(&y[4_800..])
        };
        let loud = run(0.0);
        assert!(loud > 0.3, "a quiet input should be fuzzed up: {loud}");
        assert!(run(-24.0) < loud * 0.1);
    }
}
