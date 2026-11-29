// SPDX-License-Identifier: GPL-3.0-or-later
//! Echo Archive: a stereo digital delay with eight modes, tap tempo,
//! multi-tap, reverse echo and a 30-second looper.
//!
//! Inspired by classic multi-mode stereo digital delays with a "push-for-
//! preset" mode encoder. All controls mirror that layout:
//!
//! | Knob    | Echo modes            | Multi-tap modes        | Reverse echo        | Loop                |
//! |---------|-----------------------|------------------------|---------------------|---------------------|
//! | Blend   | dry / wet             | dry / wet              | dry / wet           | dry / loop          |
//! | Decay   | diffusion (smear)*    | repeat-level curve     | voices (1..25)      | direction (ends)    |
//! | Filter  | LP <- flat -> HP      | LP <- flat -> HP       | LP <- flat -> HP    | LP <- flat -> HP    |
//! | Repeats | feedback 0..99.99 %   | number of taps (1..30) | feedback            | overdub level       |
//! | Delay   | time (mode range)     | tap spacing            | window length       | speed 0.5x..2x      |
//!
//! *In "300 ms + Mod" Decay sets modulation depth instead.
//!
//! Tap / Record footswitch: two or more short taps set the delay time
//! (averaged); holding it for 0.5 s records a loop (or overdubs one). In
//! "Multi Tap 1 s + Rev", holding it plays the last seconds of your dry
//! signal backwards instead. With the pedal bypassed, pressing it erases the
//! loop. With a mono input the echoes ping-pong between left and right.

use crate::{
    ParamDescriptor, Pedal, PedalDescriptor, Scale, Unit, ValueDisplay, choice, clamp_param,
    momentary,
};
use npl_dsp::{
    DelayLine, Lfo, Smoother, Svf, Wave,
    util::{map_log, sanitize},
};

// ------------------------------------------------------------------ params

const BLEND: usize = 0;
const DECAY: usize = 1;
const FILTER: usize = 2;
const REPEATS: usize = 3;
const DELAY: usize = 4;
const MODE: usize = 5;
const TAP: usize = 6;

const MODES: &[&str] = &[
    "Echo · 3 s",
    "Echo · 1 s",
    "Echo · 300 ms + Mod",
    "Multi Tap · 3 s",
    "Multi Tap · 1 s",
    "Multi Tap · 1 s + Rev",
    "Déjà Vu · Reverse Echo",
    "Déjà Vu · Loop",
];

/// Delay taper: mostly exponential, fine control of short times, full range at the top.
const DELAY_CURVE: f32 = 2.2;

const fn delay_range(lo: f32, hi: f32) -> Scale {
    Scale::Power {
        lo,
        hi,
        curve: DELAY_CURVE,
        unit: Unit::Milliseconds,
    }
}

/// What the Delay knob does in each mode (same order as [`MODES`]): a time in
/// ms, or the loop's playback speed. Used by the DSP and shown by the UI.
const DELAY_SCALES: [Scale; 8] = [
    delay_range(1.8, 3150.0),
    delay_range(0.6, 1050.0),
    delay_range(0.2, 350.0),
    delay_range(1.8, 3150.0),
    delay_range(0.6, 1050.0),
    delay_range(0.6, 1050.0),
    delay_range(0.2, 3150.0),
    // Loop: speed 0.5x .. 2x, noon = 1x.
    Scale::Exp {
        lo: 0.5,
        hi: 2.0,
        unit: Unit::Multiplier,
    },
];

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
    id: "echo-archive",
    name: "Echo Archive",
    description: "Stereo multi-mode digital delay: echoes, multi-tap, reverse echo and a 30 s looper.",
    params: &[
        knob("blend", "Blend", 0.5),
        knob("decay", "Decay", 0.0),
        knob("filter", "Filter", 0.5),
        knob("repeats", "Repeats", 0.35),
        knob("delay", "Delay", 0.5).shown(ValueDisplay::ByChoice {
            choice: "mode",
            scales: &DELAY_SCALES,
        }),
        choice("mode", "Mode", MODES, 1),
        momentary("tap", "Tap / Record"),
    ],
    indicators: &["Beat", "Loop", "Rec"],
    presets_by: Some("mode"),
};

// ------------------------------------------------------------------ modes

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Echo3,
    Echo1,
    EchoMod,
    Multi3,
    Multi1,
    Multi1Rev,
    Reverse,
    Loop,
}

impl Mode {
    fn from_index(i: usize) -> Self {
        match i {
            0 => Mode::Echo3,
            1 => Mode::Echo1,
            2 => Mode::EchoMod,
            3 => Mode::Multi3,
            4 => Mode::Multi1,
            5 => Mode::Multi1Rev,
            6 => Mode::Reverse,
            _ => Mode::Loop,
        }
    }

    /// Delay-knob range in milliseconds (min at fully counter-clockwise).
    /// The Loop mode has no delay time (its knob is a speed); it keeps the 1 s range.
    fn range_ms(self) -> (f32, f32) {
        match DELAY_SCALES[self as usize] {
            Scale::Power { lo, hi, .. } => (lo, hi),
            Scale::Exp { .. } => (0.6, 1050.0),
        }
    }

    fn is_multi(self) -> bool {
        matches!(self, Mode::Multi3 | Mode::Multi1 | Mode::Multi1Rev)
    }
}

// ------------------------------------------------------------------ constants

/// Holding Tap / Record at least this long records instead of tapping.
const HOLD_SECONDS: f32 = 0.5;
const LOOP_SECONDS: f32 = 30.0;
/// Longest backwards playback in "1 s + Rev" while the footswitch is held.
const REVERSE_HOLD_SECONDS: f32 = 6.0;
/// Main delay memory: reverse echo reads up to twice its window (2 x 3.15 s).
const DELAY_MEMORY_SECONDS: f32 = 6.5;
const MAX_TAPS: usize = 30;
const MOD_RATE_HZ: f32 = 0.6;
const MOD_DEPTH_MS: f32 = 3.0;
const DIFFUSER_MS: [f32; 4] = [3.1, 4.7, 7.9, 11.3];
const MODE_FADE_MS: f32 = 5.0;
const CONTROL_INTERVAL: u32 = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rec {
    Idle,
    /// Holding the footswitch on an empty looper, not yet 0.5 s.
    PendingNew,
    Recording,
    /// Holding the footswitch over an existing loop, not yet 0.5 s.
    PendingOverdub,
    Overdubbing,
}

/// One Schroeder allpass used to smear echoes.
#[derive(Debug, Clone, Default)]
struct Allpass {
    line: DelayLine,
    len: f32,
}

impl Allpass {
    #[inline]
    fn tick(&mut self, x: f32, g: f32) -> f32 {
        let d = self.line.read(self.len);
        let v = x + g * d;
        self.line.write(v);
        d - g * v
    }
}

/// Per-channel delay state.
#[derive(Debug, Clone, Default)]
struct Channel {
    line: DelayLine,
    history: DelayLine,
    diffusers: [Allpass; 4],
    filter: Svf,
    wet_filter: Svf,
    loop_filter: Svf,
    loop_buf: Vec<f32>,
    pending: Vec<f32>,
}

impl Channel {
    fn clear_echoes(&mut self) {
        self.line.reset();
        for d in &mut self.diffusers {
            d.line.reset();
        }
        self.filter.reset();
        self.wet_filter.reset();
    }
}

/// Simple tilt filter state: below centre = lowpass, above = highpass.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Tilt {
    Flat,
    Low,
    High,
}

#[derive(Debug)]
pub struct EchoArchive {
    sample_rate: f32,
    ch: [Channel; 2],
    scratch: Vec<f32>,

    // knobs (raw targets) and smoothers
    blend: Smoother,
    decay: Smoother,
    filter_knob: Smoother,
    repeats: Smoother,
    delay_knob: f32,
    delay_samples: Smoother,
    tilt: Tilt,

    mode: Mode,
    pending_mode: Mode,
    mode_gain: Smoother,

    lfo_l: Lfo,
    lfo_r: Lfo,

    // multi-tap
    tap_gains: [f32; MAX_TAPS],
    tap_count: usize,
    tap_norm: f32,

    // reverse echo heads
    rev_phase: f32,

    // reverse playback while holding the footswitch (1 s + Rev)
    rev_hold_active: bool,
    rev_hold_t: usize,
    rev_hold_gain: Smoother,

    // tap / record footswitch
    now: u64,
    tap_down: bool,
    press_time: u64,
    last_tap: Option<u64>,
    tap_intervals: [f32; 3],
    tap_interval_count: usize,
    tapped_ms: Option<f32>,

    // looper
    rec: Rec,
    rec_count: usize,
    loop_len: usize,
    has_loop: bool,
    play_pos: f64,
    forward: bool,
    pending_idx: Vec<u32>,
    loop_wrap_flash: u32,

    bypassed: bool,
    mono_in: bool,
    control_counter: u32,
    beat_phase: f32,
}

impl EchoArchive {
    pub fn new() -> Self {
        let mut p = Self {
            sample_rate: 48_000.0,
            ch: Default::default(),
            scratch: Vec::new(),
            blend: Smoother::new(0.5, 20.0),
            decay: Smoother::new(0.0, 30.0),
            filter_knob: Smoother::new(0.5, 30.0),
            repeats: Smoother::new(0.35, 20.0),
            delay_knob: 0.5,
            delay_samples: Smoother::new(0.0, 120.0),
            tilt: Tilt::Flat,
            mode: Mode::Echo1,
            pending_mode: Mode::Echo1,
            mode_gain: Smoother::new(1.0, MODE_FADE_MS),
            lfo_l: Lfo::new(Wave::Sine),
            lfo_r: Lfo::new(Wave::Sine),
            tap_gains: [0.0; MAX_TAPS],
            tap_count: 1,
            tap_norm: 1.0,
            rev_phase: 0.0,
            rev_hold_active: false,
            rev_hold_t: 0,
            rev_hold_gain: Smoother::new(0.0, 6.0),
            now: 0,
            tap_down: false,
            press_time: 0,
            last_tap: None,
            tap_intervals: [0.0; 3],
            tap_interval_count: 0,
            tapped_ms: None,
            rec: Rec::Idle,
            rec_count: 0,
            loop_len: 0,
            has_loop: false,
            play_pos: 0.0,
            forward: true,
            pending_idx: Vec::new(),
            loop_wrap_flash: 0,
            bypassed: false,
            mono_in: true,
            control_counter: 0,
            beat_phase: 0.0,
        };
        for (i, d) in DESCRIPTOR.params.iter().enumerate() {
            p.set_param(i, d.default);
        }
        p.prepare(48_000.0, 128);
        p.reset();
        p
    }

    fn ms_to_samples(&self, ms: f32) -> f32 {
        ms * 0.001 * self.sample_rate
    }

    /// Effective delay time in ms: the tapped time if any, else the knob.
    fn delay_ms(&self) -> f32 {
        let (lo, hi) = self.mode.range_ms();
        match self.tapped_ms {
            Some(t) => t.clamp(lo, hi),
            None => DELAY_SCALES[self.mode as usize].at(self.delay_knob),
        }
    }

    fn update_delay_target(&mut self) {
        let samples = self.ms_to_samples(self.delay_ms()).max(1.0);
        self.delay_samples.set_target(samples);
    }

    /// Recompute filters, tap gains and other slow-moving coefficients.
    fn update_control(&mut self) {
        // Tilt filter: centre (0.45..0.55) is flat.
        let f = self.filter_knob.value();
        let (tilt, cutoff) = if f < 0.45 {
            (Tilt::Low, map_log(f / 0.45, 500.0, 18_000.0))
        } else if f > 0.55 {
            (Tilt::High, map_log((f - 0.55) / 0.45, 25.0, 3_500.0))
        } else {
            (Tilt::Flat, 1_000.0)
        };
        self.tilt = tilt;
        for c in &mut self.ch {
            c.filter.set(cutoff, 0.707);
            c.wet_filter.set(cutoff, 0.707);
            c.loop_filter.set(cutoff, 0.707);
        }

        if self.mode.is_multi() {
            let n = (1.0 + 29.0 * self.repeats.value()).round() as usize;
            self.tap_count = n.clamp(1, MAX_TAPS);
            // Level curve: decay 0 = first repeat loudest (later ones fade to
            // -60 dB), 0.5 = all equal, 1 = last loudest.
            let slope = (self.decay.value() - 0.5) * 2.0 * 6.9;
            let mut energy = 0.0;
            let mut max = 0.0f32;
            for k in 0..self.tap_count {
                let x = if self.tap_count > 1 {
                    k as f32 / (self.tap_count - 1) as f32
                } else {
                    0.0
                };
                let g = (slope * x).exp();
                self.tap_gains[k] = g;
                max = max.max(g);
            }
            for k in 0..self.tap_count {
                self.tap_gains[k] /= max;
                energy += self.tap_gains[k] * self.tap_gains[k];
            }
            self.tap_norm = 1.0 / energy.sqrt().max(1.0);
        }
    }

    #[inline]
    fn tilt(filter: &mut Svf, tilt: Tilt, x: f32) -> f32 {
        match tilt {
            Tilt::Flat => x,
            Tilt::Low => filter.tick(x).low,
            Tilt::High => filter.tick(x).high,
        }
    }

    /// Gentle limiter for anything that recirculates (feedback, loop overdubs).
    #[inline]
    fn soft(x: f32) -> f32 {
        if x.abs() < 1.0 {
            x
        } else {
            x.signum() * (1.0 + (x.abs() - 1.0).tanh())
        }
    }

    fn clear_echoes(&mut self) {
        for c in &mut self.ch {
            c.clear_echoes();
        }
        self.rev_phase = 0.0;
    }

    fn erase_loop(&mut self) {
        self.has_loop = false;
        self.loop_len = 0;
        self.play_pos = 0.0;
        self.rec = Rec::Idle;
        self.forward = true;
    }

    fn handle_press(&mut self) {
        self.press_time = self.now;
        if self.bypassed {
            // Footswitch while bypassed: erase the loop.
            self.erase_loop();
            return;
        }
        if self.mode == Mode::Multi1Rev {
            self.rev_hold_active = true;
            self.rev_hold_t = 0;
            self.rev_hold_gain.set_target(1.0);
            return;
        }
        self.rec_count = 0;
        self.rec = if self.has_loop {
            Rec::PendingOverdub
        } else {
            Rec::PendingNew
        };
    }

    fn handle_release(&mut self) {
        let held = (self.now - self.press_time) as f32 / self.sample_rate;
        let was_tap = held < HOLD_SECONDS;
        match self.rec {
            Rec::Recording => {
                self.loop_len = self.rec_count.max(1);
                self.has_loop = true;
                self.play_pos = 0.0;
                self.forward = true;
            }
            Rec::PendingNew | Rec::PendingOverdub | Rec::Overdubbing | Rec::Idle => {}
        }
        self.rec = Rec::Idle;
        if self.rev_hold_active {
            self.rev_hold_gain.set_target(0.0);
        }
        if was_tap && !self.bypassed && self.mode != Mode::Loop {
            self.register_tap(self.press_time);
        }
    }

    fn register_tap(&mut self, at: u64) {
        if let Some(last) = self.last_tap {
            let interval_ms = (at - last) as f32 / self.sample_rate * 1000.0;
            let (_, hi) = self.mode.range_ms();
            if (30.0..=hi.max(1050.0) * 1.05).contains(&interval_ms) {
                let n = self.tap_interval_count.min(2);
                // Keep the last three intervals, newest first.
                self.tap_intervals.copy_within(0..n, 1);
                self.tap_intervals[0] = interval_ms;
                self.tap_interval_count = (self.tap_interval_count + 1).min(3);
                let used = &self.tap_intervals[..self.tap_interval_count];
                self.tapped_ms = Some(used.iter().sum::<f32>() / used.len() as f32);
                self.update_delay_target();
            } else {
                self.tap_interval_count = 0;
            }
        }
        self.last_tap = Some(at);
    }

    /// Advance the record state machine for one sample of `src` (stereo).
    #[inline]
    fn record(&mut self, src: [f32; 2], att: f32) {
        let hold = (HOLD_SECONDS * self.sample_rate) as usize;
        let max_len = self.ch[0].loop_buf.len();
        match self.rec {
            Rec::Idle => {}
            Rec::PendingNew | Rec::Recording => {
                if self.rec_count < max_len {
                    for (c, &s) in self.ch.iter_mut().zip(&src) {
                        c.loop_buf[self.rec_count] = Self::soft(s);
                    }
                    self.rec_count += 1;
                } else {
                    // Memory full: finish the loop here.
                    self.loop_len = max_len;
                    self.has_loop = true;
                    self.play_pos = 0.0;
                    self.rec = Rec::Idle;
                    return;
                }
                if self.rec == Rec::PendingNew && self.rec_count >= hold {
                    self.rec = Rec::Recording;
                }
            }
            Rec::PendingOverdub => {
                let idx = self.loop_index();
                if self.rec_count < self.pending_idx.len() {
                    self.pending_idx[self.rec_count] = idx as u32;
                    for (c, &s) in self.ch.iter_mut().zip(&src) {
                        c.pending[self.rec_count] = s;
                    }
                    self.rec_count += 1;
                }
                if self.rec_count >= hold.min(self.pending_idx.len()) {
                    // Confirmed: merge what was captured so far, then go live.
                    for i in 0..self.rec_count {
                        let j = self.pending_idx[i] as usize;
                        for c in &mut self.ch {
                            c.loop_buf[j] = Self::soft(c.loop_buf[j] * att + c.pending[i]);
                        }
                    }
                    self.rec = Rec::Overdubbing;
                }
            }
            Rec::Overdubbing => {
                let j = self.loop_index();
                for (c, &s) in self.ch.iter_mut().zip(&src) {
                    c.loop_buf[j] = Self::soft(c.loop_buf[j] * att + s);
                }
            }
        }
    }

    #[inline]
    fn loop_index(&self) -> usize {
        if self.loop_len == 0 {
            0
        } else {
            (self.play_pos as usize).min(self.loop_len - 1)
        }
    }

    /// Read the loop at the play head (linear interpolation) and advance it.
    #[inline]
    fn loop_playback(&mut self, speed: f64) -> [f32; 2] {
        if !self.has_loop || self.loop_len < 2 {
            return [0.0, 0.0];
        }
        let len = self.loop_len;
        let i0 = self.play_pos as usize % len;
        let i1 = (i0 + 1) % len;
        let frac = (self.play_pos - self.play_pos.floor()) as f32;
        let out = [
            self.ch[0].loop_buf[i0] + frac * (self.ch[0].loop_buf[i1] - self.ch[0].loop_buf[i0]),
            self.ch[1].loop_buf[i0] + frac * (self.ch[1].loop_buf[i1] - self.ch[1].loop_buf[i0]),
        ];
        // Don't move the head during the "pending overdub" window's alignment
        // capture; it moves normally (that's what aligns the overdub).
        let step = if self.forward { speed } else { -speed };
        self.play_pos += step;
        let lenf = len as f64;
        if self.play_pos >= lenf {
            self.play_pos -= lenf;
            self.loop_wrap_flash = (0.08 * self.sample_rate) as u32;
        } else if self.play_pos < 0.0 {
            self.play_pos += lenf;
            self.loop_wrap_flash = (0.08 * self.sample_rate) as u32;
        }
        out
    }

    /// One stereo sample of the echo / multi-tap / reverse engine. Returns the wet signal.
    #[inline]
    fn echo_tick(&mut self, input: [f32; 2], delay: f32, repeats: f32, decay: f32) -> [f32; 2] {
        let mono = self.mono_in;
        let tilt = self.tilt;
        match self.mode {
            Mode::Echo3 | Mode::Echo1 | Mode::EchoMod => {
                let fb = 0.9999 * repeats.powf(0.8);
                let (dl, dr) = if self.mode == Mode::EchoMod {
                    let depth = self.ms_to_samples(MOD_DEPTH_MS) * decay;
                    (
                        (delay + depth * (1.0 + self.lfo_l.tick())).max(1.0),
                        (delay + depth * (1.0 + self.lfo_r.tick())).max(1.0),
                    )
                } else {
                    (delay, delay)
                };
                let mut wet = [self.ch[0].line.read(dl), self.ch[1].line.read(dr)];
                // Smear the repeats (Decay) in echo 1 s / 3 s modes.
                if self.mode != Mode::EchoMod && decay > 0.001 {
                    let g = 0.72 * decay;
                    for (c, w) in self.ch.iter_mut().zip(wet.iter_mut()) {
                        let mut s = *w;
                        for d in &mut c.diffusers {
                            s = d.tick(s, g);
                        }
                        *w = s;
                    }
                }
                if mono {
                    // Ping-pong: L repeats feed R, R repeats feed L.
                    let x = 0.5 * (input[0] + input[1]);
                    let into_l = Self::tilt(&mut self.ch[0].filter, tilt, x + fb * wet[1]);
                    let into_r = Self::tilt(&mut self.ch[1].filter, tilt, fb * wet[0]);
                    self.ch[0].line.write(sanitize(Self::soft(into_l)));
                    self.ch[1].line.write(sanitize(Self::soft(into_r)));
                } else {
                    for (i, c) in self.ch.iter_mut().enumerate() {
                        let into = Self::tilt(&mut c.filter, tilt, input[i] + fb * wet[i]);
                        c.line.write(sanitize(Self::soft(into)));
                    }
                }
                wet
            }
            Mode::Multi3 | Mode::Multi1 | Mode::Multi1Rev => {
                let span = self.ms_to_samples(self.mode.range_ms().1);
                for (i, c) in self.ch.iter_mut().enumerate() {
                    c.line.write(if mono {
                        0.5 * (input[0] + input[1])
                    } else {
                        input[i]
                    });
                }
                let mut wet = [0.0f32; 2];
                for k in 0..self.tap_count {
                    let d = delay * (k + 1) as f32;
                    if d > span {
                        break;
                    }
                    let g = self.tap_gains[k] * self.tap_norm;
                    if mono {
                        // Alternate taps left / right.
                        let side = k % 2;
                        wet[side] += g * self.ch[side].line.read(d);
                    } else {
                        wet[0] += g * self.ch[0].line.read(d);
                        wet[1] += g * self.ch[1].line.read(d);
                    }
                }
                for (c, w) in self.ch.iter_mut().zip(wet.iter_mut()) {
                    *w = Self::tilt(&mut c.wet_filter, tilt, *w);
                }
                wet
            }
            Mode::Reverse => {
                let fb = 0.9999 * repeats.powf(0.8);
                let voices = (1.0 + 24.0 * decay).round().max(1.0);
                let window = delay.max(2.0);
                self.rev_phase += 1.0 / window;
                self.rev_phase -= self.rev_phase.floor();
                let gain = if voices <= 1.0 { 1.0 } else { 2.0 / voices };
                let mut wet = [0.0f32; 2];
                let n = voices as usize;
                for v in 0..n {
                    let p = (self.rev_phase + v as f32 / voices).fract();
                    let w = (core::f32::consts::PI * p).sin().powi(2);
                    // Read backwards: the delay grows twice as fast as time passes.
                    let d = 1.0 + 2.0 * window * p;
                    for (c, out) in self.ch.iter().zip(wet.iter_mut()) {
                        *out += gain * w * c.line.read(d);
                    }
                }
                for (i, c) in self.ch.iter_mut().enumerate() {
                    let x = if mono {
                        0.5 * (input[0] + input[1])
                    } else {
                        input[i]
                    };
                    let into = Self::tilt(&mut c.filter, tilt, x + fb * wet[i]);
                    c.line.write(sanitize(Self::soft(into)));
                }
                wet
            }
            Mode::Loop => [0.0, 0.0],
        }
    }

    /// Backwards playback of the recent dry signal while the footswitch is held.
    #[inline]
    fn reverse_hold_tick(&mut self) -> [f32; 2] {
        let g = self.rev_hold_gain.tick();
        if !self.rev_hold_active {
            return [0.0, 0.0];
        }
        let max_t = (REVERSE_HOLD_SECONDS * self.sample_rate) as usize;
        if self.rev_hold_t >= max_t {
            self.rev_hold_gain.set_target(0.0);
        }
        // Sample from (press - t) is 2t + 1 samples ago.
        let d = (2 * self.rev_hold_t + 1) as f32;
        let out = [
            g * self.ch[0].history.read(d),
            g * self.ch[1].history.read(d),
        ];
        self.rev_hold_t += 1;
        if g <= 0.0 && self.rev_hold_gain.target() == 0.0 {
            self.rev_hold_active = false;
        }
        out
    }
}

impl Default for EchoArchive {
    fn default() -> Self {
        Self::new()
    }
}

impl Pedal for EchoArchive {
    fn descriptor(&self) -> &'static PedalDescriptor {
        &DESCRIPTOR
    }

    fn prepare(&mut self, sample_rate: f32, max_block: usize) {
        self.sample_rate = sample_rate;
        let loop_len = (LOOP_SECONDS * sample_rate) as usize;
        let pending_len = (HOLD_SECONDS * sample_rate) as usize + 1;
        for c in &mut self.ch {
            c.line
                .allocate((DELAY_MEMORY_SECONDS * sample_rate) as usize);
            c.history
                .allocate((2.0 * REVERSE_HOLD_SECONDS * sample_rate) as usize + 8);
            for (d, &ms) in c.diffusers.iter_mut().zip(&DIFFUSER_MS) {
                d.len = ms * 0.001 * sample_rate;
                d.line.allocate(d.len as usize + 4);
            }
            c.filter.prepare(sample_rate);
            c.wet_filter.prepare(sample_rate);
            c.loop_filter.prepare(sample_rate);
            c.loop_buf = vec![0.0; loop_len];
            c.pending = vec![0.0; pending_len];
        }
        self.pending_idx = vec![0; pending_len];
        self.scratch = vec![0.0; max_block.max(1)];
        for s in [
            &mut self.blend,
            &mut self.decay,
            &mut self.filter_knob,
            &mut self.repeats,
            &mut self.delay_samples,
            &mut self.mode_gain,
            &mut self.rev_hold_gain,
        ] {
            s.prepare(sample_rate);
        }
        self.lfo_l.prepare(sample_rate);
        self.lfo_l.set_rate(MOD_RATE_HZ);
        self.lfo_r.prepare(sample_rate);
        self.lfo_r.set_rate(MOD_RATE_HZ * 1.01);
        self.erase_loop();
        self.update_delay_target();
        self.update_control();
    }

    fn reset(&mut self) {
        for s in [
            &mut self.blend,
            &mut self.decay,
            &mut self.filter_knob,
            &mut self.repeats,
            &mut self.delay_samples,
            &mut self.mode_gain,
        ] {
            let t = s.target();
            s.snap(t);
        }
        self.mode = self.pending_mode;
        self.mode_gain.snap(1.0);
        self.rev_hold_gain.snap(0.0);
        self.rev_hold_active = false;
        for c in &mut self.ch {
            c.clear_echoes();
            c.history.reset();
            c.loop_filter.reset();
        }
        self.lfo_l.reset();
        self.lfo_r.reset();
        self.erase_loop();
        self.tap_down = false;
        self.update_delay_target();
        let t = self.delay_samples.target();
        self.delay_samples.snap(t);
        self.update_control();
    }

    fn set_param(&mut self, index: usize, value: f32) {
        let Some(d) = DESCRIPTOR.params.get(index) else {
            return;
        };
        let v = clamp_param(d, value);
        match index {
            BLEND => self.blend.set_target(v),
            DECAY => self.decay.set_target(v),
            FILTER => self.filter_knob.set_target(v),
            REPEATS => self.repeats.set_target(v),
            DELAY => {
                if (v - self.delay_knob).abs() > 1e-4 {
                    // Turning Delay overrides a tapped tempo.
                    self.tapped_ms = None;
                    self.tap_interval_count = 0;
                }
                self.delay_knob = v;
                self.update_delay_target();
            }
            MODE => self.pending_mode = Mode::from_index(v.round() as usize),
            TAP => {
                let down = v >= 0.5;
                if down && !self.tap_down {
                    self.tap_down = true;
                    self.handle_press();
                } else if !down && self.tap_down {
                    self.tap_down = false;
                    self.handle_release();
                }
            }
            _ => {}
        }
    }

    fn process(&mut self, buf: &mut [f32]) {
        // Mono in: run in stereo (ping-pong) and fold back to mono.
        let mut start = 0;
        while start < buf.len() {
            let end = (start + self.scratch.len()).min(buf.len());
            let mut scratch = core::mem::take(&mut self.scratch);
            let right = &mut scratch[..end - start];
            right.copy_from_slice(&buf[start..end]);
            self.process_stereo(&mut buf[start..end], right);
            for (l, r) in buf[start..end].iter_mut().zip(right.iter()) {
                *l = 0.5 * (*l + *r);
            }
            self.scratch = scratch;
            start = end;
        }
    }

    fn process_stereo(&mut self, left: &mut [f32], right: &mut [f32]) {
        let n = left.len().min(right.len());
        // Mono input (both channels identical) switches on ping-pong. Silent
        // blocks carry no information, so they keep the previous decision.
        if left[..n].iter().zip(&right[..n]).any(|(l, r)| l != r) {
            self.mono_in = false;
        } else if left[..n].iter().any(|&x| x != 0.0) {
            self.mono_in = true;
        }

        for i in 0..n {
            if self.control_counter == 0 {
                self.update_control();
            }
            self.control_counter = (self.control_counter + 1) % CONTROL_INTERVAL;

            // Mode changes fade the wet signal out, clear, and fade back in.
            if self.pending_mode != self.mode {
                if self.mode_gain.target() != 0.0 {
                    self.mode_gain.set_target(0.0);
                }
                if self.mode_gain.value() < 1.0e-3 {
                    self.mode_gain.snap(0.0);
                    self.mode = self.pending_mode;
                    self.clear_echoes();
                    self.update_delay_target();
                    let t = self.delay_samples.target();
                    self.delay_samples.snap(t);
                    self.control_counter = 0;
                    self.update_control();
                    self.mode_gain.set_target(1.0);
                }
            }
            let mode_gain = self.mode_gain.tick();

            let blend = self.blend.tick();
            let decay = self.decay.tick();
            self.filter_knob.tick();
            let repeats = self.repeats.tick();
            let delay = self.delay_samples.tick();

            let input = [left[i], right[i]];
            for (c, &x) in self.ch.iter_mut().zip(&input) {
                c.history.write(x);
            }

            let dry_gain = (2.0 * (1.0 - blend)).min(1.0);
            let wet_gain = (2.0 * blend).min(1.0);

            let mut out;
            let record_src;
            let att;
            if self.mode == Mode::Loop {
                // Direction from the Decay knob's end stops (hysteresis).
                if decay < 0.02 {
                    self.forward = false;
                } else if decay > 0.98 {
                    self.forward = true;
                }
                let speed = DELAY_SCALES[Mode::Loop as usize].at(self.delay_knob) as f64;
                let lp = self.loop_playback(speed);
                let tilt = self.tilt;
                let mut lp_f = [0.0; 2];
                for (k, c) in self.ch.iter_mut().enumerate() {
                    lp_f[k] = Self::tilt(&mut c.loop_filter, tilt, lp[k]);
                }
                out = [
                    dry_gain * input[0] + wet_gain * lp_f[0] * mode_gain,
                    dry_gain * input[1] + wet_gain * lp_f[1] * mode_gain,
                ];
                record_src = input;
                att = repeats;
            } else {
                let wet = self.echo_tick(input, delay, repeats, decay);
                let rev = self.reverse_hold_tick();
                out = [
                    dry_gain * input[0] + wet_gain * (wet[0] + rev[0]) * mode_gain,
                    dry_gain * input[1] + wet_gain * (wet[1] + rev[1]) * mode_gain,
                ];
                record_src = out;
                att = 1.0;
                // An existing loop keeps playing on top of the echoes.
                let lp = self.loop_playback(1.0);
                out[0] += lp[0];
                out[1] += lp[1];
            }

            self.record(record_src, att);

            left[i] = out[0];
            right[i] = out[1];

            // Beat light timing.
            let period = if self.mode == Mode::Loop {
                self.loop_beat_samples()
            } else {
                delay.max(1.0)
            };
            self.beat_phase += 1.0 / period;
            if self.beat_phase >= 1.0 {
                self.beat_phase -= self.beat_phase.floor();
            }
            if self.loop_wrap_flash > 0 {
                self.loop_wrap_flash -= 1;
            }
            self.now += 1;
        }
    }

    fn indicator(&self, index: usize) -> f32 {
        match index {
            // Beat: lit for the first part of each period; solid when very short.
            0 => {
                let period_s = if self.mode == Mode::Loop {
                    if !self.has_loop {
                        return 0.0;
                    }
                    self.loop_beat_samples() / self.sample_rate
                } else {
                    self.delay_samples.value() / self.sample_rate
                };
                let lit_fraction = (0.09 / period_s.max(1e-3)).clamp(0.25, 1.0);
                if period_s < 0.05 || self.beat_phase < lit_fraction {
                    1.0
                } else {
                    0.0
                }
            }
            // Loop: lit while a loop is stored, blinks off at each loop start.
            1 => {
                if self.has_loop && self.loop_wrap_flash == 0 {
                    1.0
                } else {
                    0.0
                }
            }
            // Rec: recording or overdubbing (dim while still deciding tap vs hold).
            2 => match self.rec {
                Rec::Recording | Rec::Overdubbing => 1.0,
                Rec::PendingNew | Rec::PendingOverdub => 0.4,
                Rec::Idle => 0.0,
            },
            _ => 0.0,
        }
    }

    fn bypass_changed(&mut self, bypassed: bool) {
        self.bypassed = bypassed;
        if bypassed {
            // Stop any recording in progress, keep what's stored.
            if self.rec == Rec::Recording {
                self.loop_len = self.rec_count.max(1);
                self.has_loop = true;
                self.play_pos = 0.0;
            }
            self.rec = Rec::Idle;
        }
    }

    fn bypass_finished(&mut self) {
        // True-bypass style: echoes stop, but the loop stays in memory.
        self.clear_echoes();
        self.rev_hold_active = false;
        self.rev_hold_gain.snap(0.0);
    }
}

impl EchoArchive {
    /// Estimated beat of the loop: loop length divided by a power of two so
    /// that it lands between about 0.35 and 1 second.
    fn loop_beat_samples(&self) -> f32 {
        if !self.has_loop {
            return self.sample_rate;
        }
        let mut beat = self.loop_len as f32;
        while beat > self.sample_rate {
            beat *= 0.5;
        }
        beat.max(1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::f32::consts::PI;

    const SR: f32 = 48_000.0;

    fn pedal(settings: &[(usize, f32)]) -> EchoArchive {
        let mut p = EchoArchive::new();
        p.prepare(SR, 128);
        for &(i, v) in settings {
            p.set_param(i, v);
        }
        p.reset();
        p
    }

    fn run(p: &mut EchoArchive, l: &mut [f32], r: &mut [f32]) {
        for (cl, cr) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            p.process_stereo(cl, cr);
        }
    }

    fn peak_index(x: &[f32], from: usize) -> usize {
        x[from..]
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
            .unwrap()
            .0
            + from
    }

    fn ms(m: f32) -> usize {
        (m * 0.001 * SR) as usize
    }

    #[test]
    fn delay_knob_ranges_match_modes() {
        let mut p = pedal(&[(MODE, 1.0), (DELAY, 1.0)]);
        assert!((p.delay_ms() - 1050.0).abs() < 1.0);
        p.set_param(DELAY, 0.0);
        assert!((p.delay_ms() - 0.6).abs() < 0.01);
        p.set_param(MODE, 0.0);
        for _ in 0..100 {
            p.process_stereo(&mut [0.0; 64], &mut [0.0; 64]);
        }
        p.set_param(DELAY, 1.0);
        assert!((p.delay_ms() - 3150.0).abs() < 1.0);
    }

    #[test]
    fn shown_delay_matches_dsp() {
        // The UI prints DELAY_SCALES[mode].at(knob): it must be the real delay time.
        assert_eq!(DELAY_SCALES.len(), MODES.len());
        let mut p = pedal(&[]);
        for (i, scale) in DELAY_SCALES.iter().enumerate() {
            p.mode = Mode::from_index(i);
            assert_eq!(p.mode as usize, i, "Mode order must follow MODES");
            if p.mode == Mode::Loop {
                assert_eq!(scale.unit(), Unit::Multiplier);
                continue;
            }
            for k in [0.0, 0.1, 0.37, 0.5, 0.9, 1.0] {
                p.delay_knob = k;
                assert_eq!(p.delay_ms(), scale.at(k), "mode {i}, knob {k}");
            }
        }
        // Loop speed: noon = 1x, ends 0.5x and 2x.
        let s = DELAY_SCALES[Mode::Loop as usize];
        assert!((s.at(0.5) - 1.0).abs() < 1e-6);
        assert!((s.at(0.0) - 0.5).abs() < 1e-6 && (s.at(1.0) - 2.0).abs() < 1e-6);
    }

    #[test]
    fn mono_input_ping_pongs() {
        // Echo 1 s, ~250 ms, 100 % wet, some feedback.
        let mut p = pedal(&[(MODE, 1.0), (BLEND, 1.0), (REPEATS, 0.6)]);
        p.tapped_ms = Some(250.0);
        p.update_delay_target();
        let t = p.delay_samples.target();
        p.delay_samples.snap(t);
        let n = ms(1100.0);
        let mut l = vec![0.0f32; n];
        let mut r = vec![0.0f32; n];
        l[0] = 1.0;
        r[0] = 1.0;
        run(&mut p, &mut l, &mut r);
        let window = |x: &[f32], at: usize| {
            x[at - 200..at + 200]
                .iter()
                .fold(0.0f32, |m, v| m.max(v.abs()))
        };
        // 1st repeat left, 2nd right, 3rd left.
        assert!(
            window(&l, ms(250.0)) > 5.0 * window(&r, ms(250.0)),
            "1st repeat should be left"
        );
        assert!(
            window(&r, ms(500.0)) > 5.0 * window(&l, ms(500.0)),
            "2nd repeat should be right"
        );
        assert!(
            window(&l, ms(750.0)) > 5.0 * window(&r, ms(750.0)),
            "3rd repeat should be left"
        );
    }

    #[test]
    fn stereo_input_stays_on_its_side() {
        let mut p = pedal(&[(MODE, 1.0), (BLEND, 1.0), (REPEATS, 0.5)]);
        let n = ms(1500.0);
        let mut l = vec![0.0f32; n];
        let mut r = vec![0.0f32; n];
        l[0] = 1.0; // left only -> not mono
        run(&mut p, &mut l, &mut r);
        let energy = |x: &[f32]| x.iter().map(|v| v * v).sum::<f32>();
        assert!(
            energy(&r) < 1e-6 * energy(&l).max(1e-9),
            "right should stay silent"
        );
    }

    #[test]
    fn multi_tap_produces_exact_repeat_count() {
        // Multi Tap 1 s, 5 taps (repeats knob: (5-1)/29), equal levels, 100 ms spacing.
        let mut p = pedal(&[
            (MODE, 4.0),
            (BLEND, 1.0),
            (DECAY, 0.5),
            (REPEATS, 4.0 / 29.0),
        ]);
        p.tapped_ms = Some(100.0);
        p.update_delay_target();
        let t = p.delay_samples.target();
        p.delay_samples.snap(t);
        let n = ms(900.0);
        let mut l = vec![0.0f32; n];
        let mut r = vec![0.0f32; n];
        l[0] = 1.0;
        r[0] = 1.0;
        run(&mut p, &mut l, &mut r);
        let sum: Vec<f32> = l.iter().zip(&r).map(|(a, b)| a.abs() + b.abs()).collect();
        let hits = (1..=8)
            .filter(|k| {
                sum[ms(100.0 * *k as f32) - 50..ms(100.0 * *k as f32) + 50]
                    .iter()
                    .any(|v| *v > 0.05)
            })
            .count();
        assert_eq!(hits, 5, "expected exactly 5 taps");
    }

    #[test]
    fn taps_set_the_delay_time() {
        let mut p = pedal(&[(MODE, 1.0)]);
        let block = [0.0f32; 64];
        let advance = |p: &mut EchoArchive, samples: usize| {
            let mut done = 0;
            while done < samples {
                let k = (samples - done).min(64);
                let (mut l, mut r) = (block, block);
                p.process_stereo(&mut l[..k], &mut r[..k]);
                done += k;
            }
        };
        for _ in 0..4 {
            p.set_param(TAP, 1.0);
            advance(&mut p, ms(20.0));
            p.set_param(TAP, 0.0);
            advance(&mut p, ms(380.0));
        }
        let tapped = p.tapped_ms.expect("tap tempo set");
        assert!((tapped - 400.0).abs() < 3.0, "tapped {tapped} ms");
        // Turning Delay overrides the tap.
        p.set_param(DELAY, 0.2);
        assert!(p.tapped_ms.is_none());
    }

    #[test]
    fn hold_records_a_loop_that_plays_back() {
        let mut p = pedal(&[(MODE, 7.0), (BLEND, 0.5)]);
        let sr = SR as usize;
        let tone = |i: usize| 0.3 * (2.0 * PI * 220.0 * i as f32 / SR).sin();
        // Hold for 1 s while playing a tone.
        p.set_param(TAP, 1.0);
        let (mut l, mut r): (Vec<f32>, Vec<f32>) =
            ((0..sr).map(tone).collect(), (0..sr).map(tone).collect());
        run(&mut p, &mut l, &mut r);
        p.set_param(TAP, 0.0);
        assert!(p.has_loop);
        assert!((p.loop_len as i64 - sr as i64).abs() < 200);
        // Silence in: the loop should play the tone back.
        let (mut l, mut r) = (vec![0.0f32; sr], vec![0.0f32; sr]);
        run(&mut p, &mut l, &mut r);
        let rms = (l.iter().map(|v| v * v).sum::<f32>() / sr as f32).sqrt();
        assert!(rms > 0.1, "loop playback rms {rms}");
        // Bypass + footswitch erases it.
        p.bypass_changed(true);
        p.set_param(TAP, 1.0);
        p.set_param(TAP, 0.0);
        assert!(!p.has_loop);
    }

    #[test]
    fn short_press_does_not_record() {
        let mut p = pedal(&[(MODE, 7.0)]);
        p.set_param(TAP, 1.0);
        let (mut l, mut r) = (vec![0.1f32; ms(200.0)], vec![0.1f32; ms(200.0)]);
        run(&mut p, &mut l, &mut r);
        p.set_param(TAP, 0.0);
        assert!(!p.has_loop);
    }

    #[test]
    fn reverse_echo_plays_backwards() {
        // A rising ramp burst comes back as a falling one.
        let mut p = pedal(&[(MODE, 6.0), (BLEND, 1.0), (DECAY, 0.0), (REPEATS, 0.0)]);
        p.tapped_ms = Some(200.0);
        p.update_delay_target();
        let t = p.delay_samples.target();
        p.delay_samples.snap(t);
        let n = ms(1000.0);
        let burst = ms(50.0);
        let mut l: Vec<f32> = (0..n)
            .map(|i| {
                if i < burst {
                    i as f32 / burst as f32 * 0.5
                } else {
                    0.0
                }
            })
            .collect();
        let mut r = l.clone();
        run(&mut p, &mut l, &mut r);
        // Find where the echo appears and check its envelope falls rather than rises.
        let start = l[burst..]
            .iter()
            .position(|v| v.abs() > 0.02)
            .map(|i| i + burst)
            .expect("echo");
        let seg = &l[start..(start + burst).min(n)];
        let first = seg[..seg.len() / 3]
            .iter()
            .fold(0.0f32, |m, v| m.max(v.abs()));
        let last = seg[2 * seg.len() / 3..]
            .iter()
            .fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(
            first > last,
            "reverse echo should start loud: first {first}, last {last}"
        );
    }

    #[test]
    fn max_feedback_stays_bounded() {
        let mut p = pedal(&[(MODE, 2.0), (REPEATS, 1.0), (DECAY, 1.0), (BLEND, 1.0)]);
        let n = ms(4000.0);
        let mut l: Vec<f32> = (0..n)
            .map(|i| {
                if i < 4800 {
                    (i as f32 * 0.07).sin()
                } else {
                    0.0
                }
            })
            .collect();
        let mut r = l.clone();
        run(&mut p, &mut l, &mut r);
        assert!(l.iter().chain(&r).all(|v| v.is_finite() && v.abs() < 5.0));
        let _ = peak_index(&l, 0);
    }
}
