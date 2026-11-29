// SPDX-License-Identifier: GPL-3.0-or-later
//! Tidal Memory: a two-channel "ambient sampler" inspired by clock-driven
//! stereo looper/reverb pedals.
//!
//! * The **wet channel** is a spatial effect: Reverb, Delay or Slip (a
//!   granular slice re-player). Its footswitch toggles it; holding it
//!   **freezes** the sound.
//! * The **micro-looper** is always listening. Tap its footswitch to play
//!   back the last few seconds as a loop (in Env, Tape or Stretch mode); tap
//!   again to go back to listening (which replaces the loop). Hold it to
//!   overdub your clean signal.
//! * **Clock** sets the sample rate both channels run at, from 2 kHz to
//!   64 kHz in harmonic steps. Halving it halves the speed and pitch of
//!   everything and doubles the times and the loop length; low settings get
//!   gritty and aliased. **Routing** chooses what the wet channel processes
//!   when both channels are on: the input, input + loop, or just the loop.
//!
//! Implementation notes: both channels run inside a "clock domain" at the
//! Clock rate (resampled to and from the host rate, with analog-style
//! anti-alias and reconstruction filters that track the clock), so every
//! buffer and time constant is in clock ticks, exactly like hardware whose
//! converter clock is turned down. The dry signal never enters the clock
//! domain, so it stays clean.
//!
//! Not modelled: MIDI, expression/CV, presets, knob ramping, the "classic"
//! character option and sync between the channels.

// Stereo code indexes left/right (k = 0, 1) across several arrays at once;
// index loops read more clearly than nested zips here.
#![allow(clippy::needless_range_loop)]

use crate::{
    ParamDescriptor, Pedal, PedalDescriptor, Unit, ValueDisplay, choice, clamp_param, detent_value,
    momentary, switch,
};
use npl_dsp::{Smoother, Svf, util::sanitize};

// ------------------------------------------------------------------ params

const TIME: usize = 0;
const WET_MODIFY: usize = 1;
const WET_MODE: usize = 2;
const WET_FS: usize = 3;
const LENGTH: usize = 4;
const LOOP_MODIFY: usize = 5;
const LOOP_MODE: usize = 6;
const LOOP_FS: usize = 7;
const MIX: usize = 8;
const CLOCK: usize = 9;
const ROUTING: usize = 10;
const SPREAD: usize = 11;
const SMOOTH: usize = 12;
const TRAILS: usize = 13;
const LATCH: usize = 14;
const NO_DUB: usize = 15;
const DRY_KILL: usize = 16;
const HALF_LOOP: usize = 17;
const DIRECT_LOOP: usize = 18;
const TONE: usize = 19;
const FADE: usize = 20;

const WET_MODES: &[&str] = &["Reverb", "Delay", "Slip"];
const LOOP_MODES: &[&str] = &["Env", "Tape", "Stretch"];
const ROUTINGS: &[&str] = &["In", "Loop + In", "Loop"];

const fn knob(
    id: &'static str,
    name: &'static str,
    default: f32,
    group: &'static str,
) -> ParamDescriptor {
    ParamDescriptor {
        id,
        name,
        min: 0.0,
        max: 1.0,
        default,
        unit: Unit::Normalized,
        group,
        options: &[],
        display: ValueDisplay::Auto,
    }
}

const fn in_group(p: ParamDescriptor, group: &'static str) -> ParamDescriptor {
    ParamDescriptor { group, ..p }
}

pub(crate) static DESCRIPTOR: PedalDescriptor = PedalDescriptor {
    id: "tidal-memory",
    name: "Tidal Memory",
    description: "Clock-driven ambient sampler: reverb, delay or slip into an always-listening micro-looper.",
    params: &[
        knob("time", "Time", 0.5, "Wet"),
        knob("wet_modify", "Modify", 0.5, "Wet"),
        in_group(choice("wet_mode", "Mode", WET_MODES, 0), "Wet"),
        in_group(momentary("wet_fs", "Wet · hold: freeze"), "Wet"),
        knob("length", "Length", 1.0, "Micro-looper"),
        knob("loop_modify", "Modify", 0.69, "Micro-looper"),
        in_group(choice("loop_mode", "Mode", LOOP_MODES, 1), "Micro-looper"),
        in_group(momentary("loop_fs", "Loop · hold: overdub"), "Micro-looper"),
        knob("mix", "Mix", 0.5, "Shared"),
        knob("clock", "Clock", 0.8, "Shared").shown(ValueDisplay::Detents {
            values: &CLOCK_STEPS,
            unit: Unit::Hertz,
            glide: Some("smooth"),
        }),
        in_group(choice("routing", "Routing", ROUTINGS, 0), "Shared"),
        switch("spread", "Spread (stereo)", false, "Options"),
        switch("smooth", "Smooth clock", false, "Options"),
        switch("trails", "Trails", false, "Options"),
        switch("latch", "Latch holds", false, "Options"),
        switch("no_dub", "No dub", false, "Options"),
        switch("dry_kill", "Dry kill", false, "Options"),
        switch("half_loop", "Half loop length", false, "Options"),
        switch("direct_loop", "Direct micro-loop", false, "Options"),
        knob("tone", "Wet tone", 1.0, "Options"),
        knob("fade", "Overdub fade", 0.0, "Options"),
    ],
    indicators: &["Wet", "Freeze", "Loop"],
    presets_by: None,
};

// ------------------------------------------------------------------ constants

/// Panel clock positions (Hz).
const CLOCK_STEPS: [f32; 11] = [
    2_000.0, 3_000.0, 4_000.0, 6_000.0, 8_000.0, 12_000.0, 16_000.0, 24_000.0, 32_000.0, 48_000.0,
    64_000.0,
];
/// Footswitch press longer than this counts as a hold.
const HOLD_SECONDS: f32 = 0.4;
/// Loop memory per channel, in clock ticks (about 4 s at 32 kHz).
const LOOP_TICKS: usize = 1 << 17;
/// Delay / slip memory per channel, in clock ticks.
const WET_TICKS: usize = 1 << 16;
/// Reverb line lengths at Time = 0 (ticks), mutually prime-ish.
const REVERB_LINES: [f32; 8] = [
    1_031.0, 1_327.0, 1_523.0, 1_801.0, 2_063.0, 2_333.0, 2_647.0, 2_953.0,
];
const REVERB_MAX_SCALE: f32 = 3.6;
const DIFFUSERS: [usize; 4] = [142, 107, 379, 277];
/// Delay-time crossfade (ticks) for click-free, pitch-free time changes.
const DELAY_FADE: f32 = 2_048.0;
/// Short fade at loop edges (ticks), against clicks.
const EDGE: f32 = 96.0;
/// Tape speeds selected by Modify, in eight zones.
const TAPE_SPEEDS: [f32; 8] = [-4.0, -2.0, -1.0, -0.5, 0.5, 1.0, 2.0, 4.0];

// ------------------------------------------------------------------ helpers

/// A plain circular buffer in clock ticks with linear-interpolated reads.
#[derive(Debug, Clone, Default)]
struct Ring {
    buf: Vec<f32>,
    write: usize,
}

impl Ring {
    fn allocate(&mut self, len: usize) {
        self.buf = vec![0.0; len];
        self.write = 0;
    }
    fn clear(&mut self) {
        self.buf.fill(0.0);
        self.write = 0;
    }
    #[inline]
    fn len(&self) -> usize {
        self.buf.len()
    }
    #[inline]
    fn push(&mut self, x: f32) {
        if self.buf.is_empty() {
            return;
        }
        self.buf[self.write] = x;
        self.write = (self.write + 1) % self.buf.len();
    }
    /// Sample written `delay` ticks ago (>= 1).
    #[inline]
    fn tap(&self, delay: f32) -> f32 {
        let n = self.buf.len();
        if n == 0 {
            return 0.0;
        }
        self.at(self.write as f32 - delay.clamp(1.0, (n - 2) as f32))
    }
    /// Sample at absolute (fractional, wrapping) position.
    #[inline]
    fn at(&self, pos: f32) -> f32 {
        let n = self.buf.len();
        if n == 0 {
            return 0.0;
        }
        let p = pos.rem_euclid(n as f32);
        let i0 = (p as usize).min(n - 1);
        let i1 = (i0 + 1) % n;
        let f = p - i0 as f32;
        self.buf[i0] + f * (self.buf[i1] - self.buf[i0])
    }
}

#[inline]
fn hann(phase: f32) -> f32 {
    let s = (core::f32::consts::PI * phase.clamp(0.0, 1.0)).sin();
    s * s
}

/// Gentle limiter for recirculating paths: transparent below 1.
#[inline]
fn soft(x: f32) -> f32 {
    if x.abs() < 1.0 {
        x
    } else {
        x.signum() * (1.0 + (x.abs() - 1.0).tanh())
    }
}

/// A grain player: two Hann-windowed grains, half a grain apart. Each grain
/// starts at a position chosen by the caller and reads at `speed`.
#[derive(Debug, Clone, Copy, Default)]
struct Grains {
    age: [f32; 2],
    start: [f32; 2],
}

impl Grains {
    fn reset(&mut self) {
        self.age = [0.0, 0.5];
        self.start = [0.0, 0.0];
    }
}

// ------------------------------------------------------------------ the pedal

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WetMode {
    Reverb,
    Delay,
    Slip,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LoopMode {
    Env,
    Tape,
    Stretch,
}

/// Values handed from the host-rate controls into each clock tick.
#[derive(Debug, Clone, Copy)]
struct TickCtl {
    time: f32,
    wet_modify: f32,
    loop_modify: f32,
    length: f32,
    wet_in_gain: f32,
    wet_out_gain: f32,
    loop_gain: f32,
    envelope: f32,
}

#[derive(Debug)]
pub struct TidalMemory {
    sample_rate: f32,
    clock_hz: f32,
    clock: Smoother,
    tick_phase: f32,
    prev_out: [f32; 2],
    cur_out: [f32; 2],
    pre: [Svf; 2],
    post: [Svf; 2],

    // controls
    time: Smoother,
    wet_modify: Smoother,
    loop_modify: f32,
    length: Smoother,
    mix: Smoother,
    tone: f32,
    fade: f32,
    clock_knob: f32,
    wet_mode: WetMode,
    pending_wet_mode: WetMode,
    loop_mode: LoopMode,
    routing: usize,
    spread: bool,
    smooth: bool,
    trails: bool,
    latch: bool,
    no_dub: bool,
    dry_kill: bool,
    half_loop: bool,
    direct_loop: bool,

    // footswitches
    now: u64,
    wet_down: Option<u64>,
    wet_hold_done: bool,
    loop_down: Option<u64>,
    loop_hold_done: bool,
    wet_on: bool,
    freeze: bool,
    playing: bool,
    overdub: bool,

    // gains (host rate)
    wet_in_gain: Smoother,
    wet_out_gain: Smoother,
    loop_gain: Smoother,
    envelope: f32,
    env_att: f32,
    env_rel: f32,

    // wet channel (clock domain)
    reverb_lines: [Ring; 8],
    reverb_damp: [f32; 8],
    reverb_scale: f32,
    diffusers: [[Ring; 4]; 2],
    mod_phase: f32,
    delay: [Ring; 2],
    delay_a: f32,
    delay_b: f32,
    delay_fade: f32,
    slip: [Ring; 2],
    slip_grains: [Grains; 2],
    tone_state: [f32; 2],
    tone_coef: f32,
    wet_mode_gain: f32,

    // micro-looper (clock domain)
    loop_buf: [Ring; 2],
    loop_start: f32,
    loop_len: f32,
    play_pos: f32,
    tape_speed: f32,
    stretch_pos: f32,
    loop_grains: Grains,
    env_slice: Option<f32>,
    dub_level: f32,
    /// Wet buffers hold audio (cleared once the channel has faded out).
    wet_dirty: bool,
}

impl TidalMemory {
    pub fn new() -> Self {
        let mut p = Self {
            sample_rate: 48_000.0,
            clock_hz: 32_000.0,
            clock: Smoother::new(32_000.0, 150.0),
            tick_phase: 0.0,
            prev_out: [0.0; 2],
            cur_out: [0.0; 2],
            pre: Default::default(),
            post: Default::default(),
            time: Smoother::new(0.5, 80.0),
            wet_modify: Smoother::new(0.5, 40.0),
            loop_modify: 0.69,
            length: Smoother::new(1.0, 60.0),
            mix: Smoother::new(0.5, 20.0),
            tone: 1.0,
            fade: 0.0,
            clock_knob: 0.8,
            wet_mode: WetMode::Reverb,
            pending_wet_mode: WetMode::Reverb,
            loop_mode: LoopMode::Tape,
            routing: 0,
            spread: false,
            smooth: false,
            trails: false,
            latch: false,
            no_dub: false,
            dry_kill: false,
            half_loop: false,
            direct_loop: false,
            now: 0,
            wet_down: None,
            wet_hold_done: false,
            loop_down: None,
            loop_hold_done: false,
            wet_on: true,
            freeze: false,
            playing: false,
            overdub: false,
            wet_in_gain: Smoother::new(1.0, 15.0),
            wet_out_gain: Smoother::new(1.0, 10.0),
            loop_gain: Smoother::new(0.0, 8.0),
            envelope: 0.0,
            env_att: 0.0,
            env_rel: 0.0,
            reverb_lines: Default::default(),
            reverb_damp: [0.0; 8],
            reverb_scale: 1.0,
            diffusers: Default::default(),
            mod_phase: 0.0,
            delay: Default::default(),
            delay_a: 16_000.0,
            delay_b: 16_000.0,
            delay_fade: 1.0,
            slip: Default::default(),
            slip_grains: Default::default(),
            tone_state: [0.0; 2],
            tone_coef: 1.0,
            wet_mode_gain: 1.0,
            loop_buf: Default::default(),
            loop_start: 0.0,
            loop_len: LOOP_TICKS as f32,
            play_pos: 0.0,
            tape_speed: 1.0,
            stretch_pos: 0.0,
            loop_grains: Grains::default(),
            env_slice: None,
            dub_level: 0.0,
            wet_dirty: false,
        };
        for (i, d) in DESCRIPTOR.params.iter().enumerate() {
            p.set_param(i, d.default);
        }
        p.prepare(48_000.0, 128);
        p
    }

    // ------------------------------------------------------------ controls

    fn clock_target(&self) -> f32 {
        // Same function the UI label uses (ValueDisplay::Detents on "clock").
        detent_value(&CLOCK_STEPS, self.clock_knob, self.smooth)
    }

    fn update_clock_target(&mut self) {
        let t = self.clock_target();
        if self.smooth {
            self.clock.set_target(t);
        } else {
            // Stepped: jump, like the panel detents.
            self.clock.snap(t);
        }
    }

    /// Retune the filters that follow the clock.
    fn set_clock(&mut self, hz: f32) {
        self.clock_hz = hz;
        let edge = (0.45 * hz).min(0.45 * self.sample_rate).min(18_000.0);
        for f in self.pre.iter_mut().chain(self.post.iter_mut()) {
            f.set(edge, 0.707);
        }
        let tone_hz = 1_500.0 * (20_000.0f32 / 1_500.0).powf(self.tone);
        self.tone_coef = 1.0 - (-2.0 * core::f32::consts::PI * tone_hz.min(0.49 * hz) / hz).exp();
    }

    fn loop_ticks(&self) -> f32 {
        if self.half_loop {
            (LOOP_TICKS / 2) as f32
        } else {
            LOOP_TICKS as f32
        }
    }

    // ------------------------------------------------------------ footswitches

    fn hold_samples(&self) -> u64 {
        (HOLD_SECONDS * self.sample_rate) as u64
    }

    fn wet_press(&mut self) {
        self.wet_down = Some(self.now);
        self.wet_hold_done = false;
    }

    fn wet_release(&mut self) {
        if self.wet_down.take().is_some() {
            if self.wet_hold_done {
                if !self.latch {
                    self.freeze = false;
                }
            } else {
                self.wet_on = !self.wet_on;
            }
        }
    }

    fn loop_press(&mut self) {
        self.loop_down = Some(self.now);
        self.loop_hold_done = false;
    }

    fn loop_release(&mut self) {
        if self.loop_down.take().is_some() {
            if self.loop_hold_done {
                if !self.latch {
                    self.overdub = false;
                }
            } else {
                self.toggle_loop();
            }
        }
    }

    fn toggle_loop(&mut self) {
        if self.playing {
            // Back to always-listening: new audio replaces the loop.
            self.playing = false;
            self.overdub = false;
        } else {
            self.start_playback();
        }
    }

    fn start_playback(&mut self) {
        self.playing = true;
        self.loop_len = self.loop_ticks();
        let write = self.loop_buf[0].write as f32;
        self.loop_start = (write - self.loop_len).rem_euclid(self.loop_buf[0].len().max(1) as f32);
        self.play_pos = 0.0;
        self.stretch_pos = 0.0;
        self.env_slice = None;
        self.loop_grains.reset();
    }

    /// Detect holds that have just passed the threshold.
    #[inline]
    fn poll_holds(&mut self) {
        let hold = self.hold_samples();
        if let Some(t) = self.wet_down
            && !self.wet_hold_done
            && self.now - t >= hold
        {
            self.wet_hold_done = true;
            self.freeze = if self.latch { !self.freeze } else { true };
        }
        if let Some(t) = self.loop_down
            && !self.loop_hold_done
            && self.now - t >= hold
        {
            self.loop_hold_done = true;
            if !self.playing {
                self.start_playback();
            }
            self.overdub = if self.latch { !self.overdub } else { true };
        }
    }

    // ------------------------------------------------------------ wet channel

    fn clear_wet(&mut self) {
        for l in &mut self.reverb_lines {
            l.clear();
        }
        self.reverb_damp = [0.0; 8];
        for side in &mut self.diffusers {
            for d in side {
                d.clear();
            }
        }
        for d in &mut self.delay {
            d.clear();
        }
        for s in &mut self.slip {
            s.clear();
        }
        for g in &mut self.slip_grains {
            g.reset();
        }
        self.slip_grains[1].age = [0.25, 0.75];
        self.tone_state = [0.0; 2];
        self.wet_dirty = false;
    }

    #[inline]
    fn reverb_tick(&mut self, x: [f32; 2], c: &TickCtl) -> [f32; 2] {
        let time = c.time;
        let smear = c.wet_modify;
        // Size follows Time, glided (sweeping Time bends pitch a little, by design).
        let target_scale = 1.0 + (REVERB_MAX_SCALE - 1.0) * time;
        self.reverb_scale += 0.0005 * (target_scale - self.reverb_scale);
        // Decay, in ticks: Time sets size and decay together.
        let t60 = (0.35 + 14.0 * time * time) * 32_000.0;
        let freeze = self.freeze;

        // Input: mono sum, diffused by Modify (smear).
        let mut inp = 0.5 * (x[0] + x[1]);
        let g = 0.72 * smear;
        if g > 0.01 {
            for (d, &len) in self.diffusers[0].iter_mut().zip(&DIFFUSERS) {
                let delayed = d.tap(len as f32);
                let v = inp + g * delayed;
                d.push(v);
                inp = delayed - g * v;
            }
        }
        if freeze {
            inp = 0.0;
        }

        // Slow modulation keeps the tail lush.
        self.mod_phase += 0.6 / 32_000.0;
        if self.mod_phase >= 1.0 {
            self.mod_phase -= 1.0;
        }
        let lfo = (core::f32::consts::TAU * self.mod_phase).sin();

        let mut taps = [0.0f32; 8];
        for (k, line) in self.reverb_lines.iter().enumerate() {
            let m = if k % 3 == 0 {
                6.0 * lfo * if k % 2 == 0 { 1.0 } else { -1.0 }
            } else {
                0.0
            };
            taps[k] = line.tap(REVERB_LINES[k] * self.reverb_scale + m);
        }
        // Damping (one-pole lowpass per line), off while frozen.
        let damp = if freeze {
            0.0
        } else {
            0.25 + 0.2 * (1.0 - smear)
        };
        for (t, d) in taps.iter_mut().zip(self.reverb_damp.iter_mut()) {
            *d += (1.0 - damp) * (*t - *d);
            *t = *d;
        }
        // 8x8 Hadamard mix (orthogonal, energy preserving).
        let mut h = taps;
        let mut span = 1;
        while span < 8 {
            for i in (0..8).step_by(span * 2) {
                for j in i..i + span {
                    let (a, b) = (h[j], h[j + span]);
                    h[j] = a + b;
                    h[j + span] = a - b;
                }
            }
            span *= 2;
        }
        let norm = 1.0 / 8f32.sqrt();
        for k in 0..8 {
            let len = REVERB_LINES[k] * self.reverb_scale;
            let gain = if freeze {
                1.0
            } else {
                10f32.powf(-3.0 * len / t60)
            };
            let sign = if k % 2 == 0 { 1.0 } else { -1.0 };
            let v = h[k] * norm * gain + sign * inp * 0.5;
            self.reverb_lines[k].push(sanitize(soft(v)));
        }
        let l = (taps[0] + taps[2] + taps[4] + taps[6]) * 0.8;
        let r = (taps[1] + taps[3] + taps[5] + taps[7]) * 0.8;
        if self.spread {
            [l, r]
        } else {
            [0.5 * (l + r); 2]
        }
    }

    #[inline]
    fn delay_tick(&mut self, x: [f32; 2], c: &TickCtl) -> [f32; 2] {
        let target = 160.0 + 65_000.0 * c.time * c.time;
        if self.delay_fade >= 1.0 && (target - self.delay_a).abs() > 2.0 {
            self.delay_b = target;
            self.delay_fade = 0.0;
        }
        let read = |ring: &Ring, a: f32, b: f32, f: f32| {
            if f >= 1.0 {
                ring.tap(a)
            } else {
                let w = 0.5 - 0.5 * (core::f32::consts::PI * f).cos();
                ring.tap(a) * (1.0 - w) + ring.tap(b) * w
            }
        };
        let wet = [
            read(&self.delay[0], self.delay_a, self.delay_b, self.delay_fade),
            read(&self.delay[1], self.delay_a, self.delay_b, self.delay_fade),
        ];
        if self.delay_fade < 1.0 {
            self.delay_fade += 1.0 / DELAY_FADE;
            if self.delay_fade >= 1.0 {
                self.delay_a = self.delay_b;
            }
        }
        // Modify = feedback; the top of the knob is a stable 100 % (it piles up like a looper).
        let fb = if self.freeze {
            1.0
        } else {
            c.wet_modify.powf(0.6)
        };
        let inp = if self.freeze { [0.0, 0.0] } else { x };
        if self.spread {
            // Ping-pong.
            let mono = 0.5 * (inp[0] + inp[1]);
            self.delay[0].push(sanitize(soft(mono + fb * wet[1])));
            self.delay[1].push(sanitize(soft(fb * wet[0])));
        } else {
            for (k, ring) in self.delay.iter_mut().enumerate() {
                ring.push(sanitize(soft(inp[k] + fb * wet[k])));
            }
        }
        wet
    }

    #[inline]
    fn slip_tick(&mut self, x: [f32; 2], c: &TickCtl) -> [f32; 2] {
        // Modify: noon = forward 1x; right = faster forward (to 2x, in semitones);
        // left = reverse (1x to 2x).
        let m = c.wet_modify;
        let speed = if m >= 0.5 {
            2f32.powf(((m - 0.5) * 24.0).round() / 12.0)
        } else {
            -(2f32.powf(((0.5 - m) * 24.0).round() / 12.0))
        };
        // Time: slice ("sampling") size.
        let size = 240.0 + 30_000.0 * c.time * c.time;
        if !self.freeze {
            for (k, ring) in self.slip.iter_mut().enumerate() {
                ring.push(x[k]);
            }
        }
        let mut out = [0.0f32; 2];
        for side in 0..2 {
            let ring = &self.slip[side];
            let grains = &mut self.slip_grains[side];
            let write = ring.write as f32;
            for gi in 0..2 {
                grains.age[gi] += 1.0 / size;
                if grains.age[gi] >= 1.0 {
                    grains.age[gi] -= 1.0;
                    // Forward slices re-play the last `size` ticks (a phrase that
                    // trails behind); reverse slices read back from "now".
                    let lead = if speed > 0.0 {
                        speed.max(1.0) * size
                    } else {
                        0.0
                    };
                    grains.start[gi] = write - 2.0 - lead;
                }
                let age = grains.age[gi];
                let pos = grains.start[gi] + speed * age * size;
                out[side] += hann(age) * ring.at(pos);
            }
        }
        if self.spread {
            out
        } else {
            [0.5 * (out[0] + out[1]); 2]
        }
    }

    // ------------------------------------------------------------ micro-looper

    #[inline]
    fn loop_read(&self, rel: f32) -> [f32; 2] {
        let pos = self.loop_start + rel;
        [self.loop_buf[0].at(pos), self.loop_buf[1].at(pos)]
    }

    #[inline]
    fn edge_gain(rel: f32, len: f32) -> f32 {
        (rel / EDGE).min((len - rel) / EDGE).clamp(0.0, 1.0)
    }

    /// One tick of loop playback. Returns the loop output.
    #[inline]
    fn loop_play(&mut self, c: &TickCtl) -> [f32; 2] {
        let full = self.loop_len;
        match self.loop_mode {
            LoopMode::Tape => {
                // Length shortens the loop from its start.
                let len = (full * (0.03 + 0.97 * c.length)).max(2.0 * EDGE + 2.0);
                let zone = ((c.loop_modify * 8.0) as usize).min(7);
                // Tape inertia: speed changes glide.
                self.tape_speed += 0.0015 * (TAPE_SPEEDS[zone] - self.tape_speed);
                self.play_pos = (self.play_pos + self.tape_speed).rem_euclid(len);
                let g = Self::edge_gain(self.play_pos, len);
                let s = self.loop_read(self.play_pos);
                [s[0] * g, s[1] * g]
            }
            LoopMode::Stretch => {
                let m = c.loop_modify;
                if m > 0.97 {
                    // Full right: no stretch.
                    self.play_pos = (self.play_pos + 1.0).rem_euclid(full);
                    self.stretch_pos = self.play_pos;
                    let g = Self::edge_gain(self.play_pos, full);
                    let s = self.loop_read(self.play_pos);
                    return [s[0] * g, s[1] * g];
                }
                // Noon freezes on the current slice; right of noon slows it
                // down forward, left plays it backwards.
                let speed = (m - 0.5) * 2.0;
                self.stretch_pos = (self.stretch_pos + speed).rem_euclid(full);
                self.play_pos = self.stretch_pos;
                let size = 300.0 + 20_000.0 * c.length * c.length;
                self.grain_read(size, self.stretch_pos)
            }
            LoopMode::Env => {
                // Above the threshold: repeat the current slice until the input stops.
                let threshold = 0.25 * 10f32.powf(-2.6 * c.loop_modify);
                let size = 300.0 + 20_000.0 * c.length * c.length;
                match self.env_slice {
                    None if c.envelope > threshold => {
                        self.env_slice = Some(self.play_pos);
                        self.loop_grains.reset();
                    }
                    Some(_) if c.envelope < 0.6 * threshold => self.env_slice = None,
                    _ => {}
                }
                match self.env_slice {
                    Some(start) => self.grain_read(size, start),
                    None => {
                        self.play_pos = (self.play_pos + 1.0).rem_euclid(full);
                        let g = Self::edge_gain(self.play_pos, full);
                        let s = self.loop_read(self.play_pos);
                        [s[0] * g, s[1] * g]
                    }
                }
            }
        }
    }

    /// Two overlapping 1x grains of `size` ticks, each starting at `anchor`.
    #[inline]
    fn grain_read(&mut self, size: f32, anchor: f32) -> [f32; 2] {
        let mut out = [0.0f32; 2];
        let full = self.loop_len;
        for gi in 0..2 {
            self.loop_grains.age[gi] += 1.0 / size;
            if self.loop_grains.age[gi] >= 1.0 {
                self.loop_grains.age[gi] -= 1.0;
                self.loop_grains.start[gi] = anchor;
            }
            let age = self.loop_grains.age[gi];
            let rel = (self.loop_grains.start[gi] + age * size).rem_euclid(full);
            let w = hann(age);
            let s = self.loop_read(rel);
            out[0] += w * s[0];
            out[1] += w * s[1];
        }
        out
    }

    // ------------------------------------------------------------ clock tick

    /// One tick of the clock domain: returns the MOOD signal (wet + loop).
    #[inline]
    fn clock_tick(&mut self, x: [f32; 2], c: &TickCtl) -> [f32; 2] {
        // Loop playback first, so it can feed the wet channel.
        let lo = if self.playing {
            self.loop_play(c)
        } else {
            [0.0, 0.0]
        };
        let lo = [lo[0] * c.loop_gain, lo[1] * c.loop_gain];

        let both_on = self.playing && c.wet_out_gain > 0.0;
        let wet_src = if both_on {
            match self.routing {
                0 => x,
                1 => [x[0] + lo[0], x[1] + lo[1]],
                _ => lo,
            }
        } else {
            x
        };
        let wet_src = [wet_src[0] * c.wet_in_gain, wet_src[1] * c.wet_in_gain];
        if c.wet_in_gain > 0.0 {
            self.wet_dirty = true;
        }
        let mut wet = match self.wet_mode {
            WetMode::Reverb => self.reverb_tick(wet_src, c),
            WetMode::Delay => self.delay_tick(wet_src, c),
            WetMode::Slip => self.slip_tick(wet_src, c),
        };
        // Wet tone (hi-cut), and mode-change fade.
        for k in 0..2 {
            self.tone_state[k] += self.tone_coef * (wet[k] - self.tone_state[k]);
            wet[k] = self.tone_state[k] * c.wet_out_gain * self.wet_mode_gain;
        }

        // What reaches the output: loop not routed through the wet channel
        // goes out directly; routed loops come back only with "Direct micro-loop".
        let loop_direct = !both_on || self.routing == 0 || self.direct_loop;
        let mood = if loop_direct {
            [wet[0] + lo[0], wet[1] + lo[1]]
        } else {
            wet
        };

        // Micro-looper recording.
        if self.playing {
            if self.overdub {
                let len_full = self.loop_len;
                let rel = self.play_pos.rem_euclid(len_full);
                let idx =
                    (self.loop_start + rel).rem_euclid(self.loop_buf[0].len() as f32) as usize;
                // Fade: how much of the old loop survives each overdub pass.
                let keep = if self.no_dub {
                    0.0
                } else {
                    1.0 - 0.5 * self.fade
                };
                self.dub_level += 0.002 * (1.0 - self.dub_level);
                for k in 0..2 {
                    let buf = &mut self.loop_buf[k].buf;
                    let old = buf[idx];
                    let new = old * keep + x[k];
                    buf[idx] = sanitize(soft(old + self.dub_level * (new - old)));
                }
            } else {
                self.dub_level = 0.0;
            }
        } else {
            // Always listening: record what the wet channel puts out (plus the
            // input), so the next loop includes the effect.
            for k in 0..2 {
                let rec = x[k] + wet[k];
                self.loop_buf[k].push(sanitize(soft(rec)));
            }
        }
        mood
    }
}

impl Default for TidalMemory {
    fn default() -> Self {
        Self::new()
    }
}

impl Pedal for TidalMemory {
    fn descriptor(&self) -> &'static PedalDescriptor {
        &DESCRIPTOR
    }

    fn prepare(&mut self, sample_rate: f32, _max_block: usize) {
        self.sample_rate = sample_rate;
        for s in [
            &mut self.clock,
            &mut self.time,
            &mut self.wet_modify,
            &mut self.length,
            &mut self.mix,
            &mut self.wet_in_gain,
            &mut self.wet_out_gain,
            &mut self.loop_gain,
        ] {
            s.prepare(sample_rate);
        }
        for f in self.pre.iter_mut().chain(self.post.iter_mut()) {
            f.prepare(sample_rate);
        }
        let max_scale_len = (REVERB_LINES[7] * REVERB_MAX_SCALE) as usize + 64;
        for l in &mut self.reverb_lines {
            l.allocate(max_scale_len);
        }
        for side in &mut self.diffusers {
            for (d, &len) in side.iter_mut().zip(&DIFFUSERS) {
                d.allocate(len + 4);
            }
        }
        for d in &mut self.delay {
            d.allocate(WET_TICKS);
        }
        for s in &mut self.slip {
            s.allocate(WET_TICKS);
        }
        for b in &mut self.loop_buf {
            b.allocate(LOOP_TICKS);
        }
        self.env_att = 1.0 - (-1.0 / (0.002 * sample_rate)).exp();
        self.env_rel = 1.0 - (-1.0 / (0.150 * sample_rate)).exp();
        self.reset();
    }

    fn reset(&mut self) {
        for s in [
            &mut self.time,
            &mut self.wet_modify,
            &mut self.length,
            &mut self.mix,
        ] {
            let t = s.target();
            s.snap(t);
        }
        let ct = self.clock_target();
        self.clock.snap(ct);
        self.set_clock(ct);
        for f in self.pre.iter_mut().chain(self.post.iter_mut()) {
            f.reset();
        }
        self.tick_phase = 0.0;
        self.prev_out = [0.0; 2];
        self.cur_out = [0.0; 2];
        self.clear_wet();
        for b in &mut self.loop_buf {
            b.clear();
        }
        self.playing = false;
        self.overdub = false;
        self.freeze = false;
        self.wet_down = None;
        self.loop_down = None;
        self.wet_mode = self.pending_wet_mode;
        self.wet_mode_gain = 1.0;
        self.wet_in_gain.snap(if self.wet_on { 1.0 } else { 0.0 });
        self.wet_out_gain.snap(if self.wet_on { 1.0 } else { 0.0 });
        self.loop_gain.snap(0.0);
        self.envelope = 0.0;
        let t = self.time.value();
        self.delay_a = 160.0 + 65_000.0 * t * t;
        self.delay_b = self.delay_a;
        self.delay_fade = 1.0;
        self.reverb_scale = 1.0 + (REVERB_MAX_SCALE - 1.0) * t;
        self.tape_speed = TAPE_SPEEDS[((self.loop_modify * 8.0) as usize).min(7)];
        self.loop_grains.reset();
        self.env_slice = None;
        self.dub_level = 0.0;
    }

    fn set_param(&mut self, index: usize, value: f32) {
        let Some(d) = DESCRIPTOR.params.get(index) else {
            return;
        };
        let v = clamp_param(d, value);
        let on = v >= 0.5;
        match index {
            TIME => self.time.set_target(v),
            WET_MODIFY => self.wet_modify.set_target(v),
            WET_MODE => {
                self.pending_wet_mode = match v.round() as usize {
                    0 => WetMode::Reverb,
                    1 => WetMode::Delay,
                    _ => WetMode::Slip,
                }
            }
            WET_FS => {
                if on && self.wet_down.is_none() {
                    self.wet_press();
                } else if !on {
                    self.wet_release();
                }
            }
            LENGTH => self.length.set_target(v),
            LOOP_MODIFY => self.loop_modify = v,
            LOOP_MODE => {
                // Switching modes keeps the loop.
                self.loop_mode = match v.round() as usize {
                    0 => LoopMode::Env,
                    1 => LoopMode::Tape,
                    _ => LoopMode::Stretch,
                };
                self.stretch_pos = self.play_pos;
                self.env_slice = None;
            }
            LOOP_FS => {
                if on && self.loop_down.is_none() {
                    self.loop_press();
                } else if !on {
                    self.loop_release();
                }
            }
            MIX => self.mix.set_target(v),
            CLOCK => {
                self.clock_knob = v;
                self.update_clock_target();
            }
            ROUTING => self.routing = (v.round() as usize).min(2),
            SPREAD => self.spread = on,
            SMOOTH => {
                self.smooth = on;
                self.update_clock_target();
            }
            TRAILS => self.trails = on,
            LATCH => self.latch = on,
            NO_DUB => self.no_dub = on,
            DRY_KILL => self.dry_kill = on,
            HALF_LOOP => self.half_loop = on,
            DIRECT_LOOP => self.direct_loop = on,
            TONE => {
                self.tone = v;
                let hz = self.clock_hz;
                self.set_clock(hz);
            }
            FADE => self.fade = v,
            _ => {}
        }
    }

    fn process(&mut self, buf: &mut [f32]) {
        for x in buf.iter_mut() {
            let [l, r] = self.frame([*x, *x]);
            *x = 0.5 * (l + r);
        }
    }

    fn process_stereo(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            [*l, *r] = self.frame([*l, *r]);
        }
    }

    fn indicator(&self, index: usize) -> f32 {
        match index {
            0 => {
                if self.wet_on {
                    1.0
                } else {
                    0.0
                }
            }
            1 => {
                if self.freeze {
                    1.0
                } else {
                    0.0
                }
            }
            2 => {
                if self.playing {
                    if self.overdub {
                        // Fast blink while overdubbing.
                        if (self.now / (self.sample_rate as u64 / 8).max(1)).is_multiple_of(2) {
                            1.0
                        } else {
                            0.3
                        }
                    } else {
                        1.0
                    }
                } else {
                    // Listening: a short blink once per loop length.
                    let period = (self.loop_ticks() / self.clock_hz * self.sample_rate) as u64;
                    let phase = self.now % period.max(1);
                    if phase < (0.08 * self.sample_rate) as u64 {
                        0.6
                    } else {
                        0.0
                    }
                }
            }
            _ => 0.0,
        }
    }

    fn bypass_finished(&mut self) {
        // True bypass: effects stop, the loop stays in memory.
        self.clear_wet();
        self.freeze = false;
        self.playing = false;
        self.overdub = false;
    }
}

impl TidalMemory {
    /// One host-rate stereo frame.
    #[inline]
    fn frame(&mut self, x: [f32; 2]) -> [f32; 2] {
        self.poll_holds();

        // Clock (smooth mode glides; stepped mode jumps).
        let hz = self.clock.tick();
        if (hz - self.clock_hz).abs() > 0.5 {
            self.set_clock(hz);
        }

        // Wet mode change: fade out, clear, fade in.
        if self.pending_wet_mode != self.wet_mode {
            self.wet_mode_gain -= 1.0 / (0.01 * self.sample_rate);
            if self.wet_mode_gain <= 0.0 {
                self.wet_mode = self.pending_wet_mode;
                self.clear_wet();
                self.wet_mode_gain = 0.0;
            }
        } else if self.wet_mode_gain < 1.0 {
            self.wet_mode_gain = (self.wet_mode_gain + 1.0 / (0.01 * self.sample_rate)).min(1.0);
        }

        // Wet on/off: trails keep the tail ringing, otherwise it cuts (fast fade) and clears.
        let wet_active = self.wet_on || self.freeze;
        self.wet_in_gain
            .set_target(if wet_active { 1.0 } else { 0.0 });
        let out_target = if wet_active || self.trails { 1.0 } else { 0.0 };
        if self.wet_out_gain.target() != out_target {
            self.wet_out_gain.set_target(out_target);
        }
        let wet_in_gain = self.wet_in_gain.tick();
        let wet_out_gain = self.wet_out_gain.tick();
        if out_target == 0.0 && wet_out_gain == 0.0 && self.wet_dirty {
            self.clear_wet();
        }
        self.loop_gain
            .set_target(if self.playing { 1.0 } else { 0.0 });
        let loop_gain = self.loop_gain.tick();

        // Input envelope (for Env mode).
        let level = 0.5 * (x[0].abs() + x[1].abs());
        let c = if level > self.envelope {
            self.env_att
        } else {
            self.env_rel
        };
        self.envelope += c * (level - self.envelope);

        let ctl = TickCtl {
            time: self.time.tick(),
            wet_modify: self.wet_modify.tick(),
            loop_modify: self.loop_modify,
            length: self.length.tick(),
            wet_in_gain,
            wet_out_gain,
            loop_gain,
            envelope: self.envelope,
        };
        let mix = self.mix.tick();

        // Into the clock domain (anti-alias filter tracks the clock).
        let xin = [self.pre[0].tick(x[0]).low, self.pre[1].tick(x[1]).low];
        self.tick_phase += self.clock_hz / self.sample_rate;
        while self.tick_phase >= 1.0 {
            self.tick_phase -= 1.0;
            self.prev_out = self.cur_out;
            self.cur_out = self.clock_tick(xin, &ctl);
        }
        // Back out: interpolate between ticks, then the reconstruction filter.
        let f = self.tick_phase;
        let mood = [
            self.post[0]
                .tick(self.prev_out[0] + f * (self.cur_out[0] - self.prev_out[0]))
                .low,
            self.post[1]
                .tick(self.prev_out[1] + f * (self.cur_out[1] - self.prev_out[1]))
                .low,
        ];

        let dry = if self.dry_kill {
            0.0
        } else {
            (2.0 * (1.0 - mix)).min(1.0)
        };
        let wet = (2.0 * mix).min(1.0);
        self.now += 1;
        [
            sanitize(dry * x[0] + wet * mood[0]),
            sanitize(dry * x[1] + wet * mood[1]),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::f32::consts::PI;

    const SR: f32 = 48_000.0;

    fn pedal(settings: &[(usize, f32)]) -> TidalMemory {
        let mut p = TidalMemory::new();
        p.prepare(SR, 128);
        for &(i, v) in settings {
            p.set_param(i, v);
        }
        p.reset();
        p
    }

    fn run(p: &mut TidalMemory, l: &mut [f32], r: &mut [f32]) {
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            p.process_stereo(a, b);
        }
    }

    fn silence(p: &mut TidalMemory, n: usize) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
        run(p, &mut l, &mut r);
        (l, r)
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
    }

    fn tone(n: usize, f: f32) -> Vec<f32> {
        (0..n)
            .map(|i| 0.3 * (2.0 * PI * f * i as f32 / SR).sin())
            .collect()
    }

    fn press(p: &mut TidalMemory, param: usize, seconds: f32) {
        p.set_param(param, 1.0);
        silence(p, (seconds * SR) as usize);
        p.set_param(param, 0.0);
    }

    #[test]
    fn clock_steps_match_the_panel() {
        let mut p = pedal(&[(CLOCK, 1.0)]);
        assert_eq!(p.clock_hz, 64_000.0);
        p.set_param(CLOCK, 0.0);
        silence(&mut p, 64);
        assert_eq!(p.clock_hz, 2_000.0);
        p.set_param(CLOCK, 0.5);
        silence(&mut p, 64);
        assert_eq!(p.clock_hz, 12_000.0);
    }

    #[test]
    fn clock_label_matches_the_clock() {
        // The UI prints detent_value(values, knob, smooth): it must be the real clock.
        let ValueDisplay::Detents { values, glide, .. } = DESCRIPTOR.params[CLOCK].display else {
            panic!("clock should have a Detents display");
        };
        assert_eq!(glide, Some(DESCRIPTOR.params[SMOOTH].id));
        for smooth in [0.0, 1.0] {
            let mut p = pedal(&[(SMOOTH, smooth)]);
            for k in [0.0, 0.07, 0.33, 0.5, 0.8, 0.96, 1.0] {
                p.set_param(CLOCK, k);
                assert_eq!(p.clock_target(), detent_value(values, k, smooth > 0.5));
            }
        }
        assert_eq!(detent_value(values, 0.8, false), 32_000.0);
    }

    #[test]
    fn delay_time_doubles_when_clock_halves() {
        let echo_at = |clock: f32| {
            let mut p = pedal(&[
                (WET_MODE, 1.0),
                (MIX, 1.0),
                (TIME, 0.3),
                (WET_MODIFY, 0.0),
                (CLOCK, clock),
            ]);
            let n = (SR * 1.5) as usize;
            let mut l = vec![0.0f32; n];
            l[100] = 1.0;
            let mut r = l.clone();
            run(&mut p, &mut l, &mut r);
            l.iter()
                .enumerate()
                .skip(200)
                .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
                .unwrap()
                .0
        };
        let fast = echo_at(1.0); // 64 kHz
        let slow = echo_at(0.9); // 48 kHz
        let ratio = (slow - 100) as f32 / (fast - 100) as f32;
        assert!(
            (ratio - 64.0 / 48.0).abs() < 0.03,
            "ratio {ratio} ({fast} vs {slow})"
        );
    }

    #[test]
    fn reverb_tail_rings_then_decays_and_freeze_holds_it() {
        let mut p = pedal(&[(WET_MODE, 0.0), (MIX, 1.0), (TIME, 0.4), (CLOCK, 1.0)]);
        let n = (SR * 0.3) as usize;
        let (mut l, mut r) = (tone(n, 330.0), tone(n, 330.0));
        run(&mut p, &mut l, &mut r);
        let (l1, _) = silence(&mut p, (SR * 0.5) as usize);
        let early = rms(&l1[..4_800]);
        assert!(early > 0.01, "tail present: {early}");
        let (l2, _) = silence(&mut p, (SR * 6.0) as usize);
        assert!(rms(&l2[l2.len() - 4_800..]) < early * 0.05, "tail decays");

        // Freeze: ring, hold, and the level stays up.
        let mut p = pedal(&[(WET_MODE, 0.0), (MIX, 1.0), (TIME, 0.4), (CLOCK, 1.0)]);
        let (mut l, mut r) = (tone(n, 330.0), tone(n, 330.0));
        p.set_param(WET_FS, 1.0);
        run(&mut p, &mut l, &mut r);
        let (l3, _) = silence(&mut p, (SR * 3.0) as usize);
        let held = rms(&l3[l3.len() - 9_600..]);
        assert!(held > 0.01, "frozen tail persists: {held}");
        p.set_param(WET_FS, 0.0);
        assert!(!p.freeze);
    }

    #[test]
    fn tap_toggles_wet_and_hold_does_not() {
        let mut p = pedal(&[]);
        assert!(p.wet_on);
        press(&mut p, WET_FS, 0.1);
        assert!(!p.wet_on);
        press(&mut p, WET_FS, 0.1);
        assert!(p.wet_on);
        press(&mut p, WET_FS, 0.8);
        assert!(p.wet_on, "a hold freezes instead of toggling");
        assert!(!p.freeze, "freeze ends on release without latch");
        let mut p = pedal(&[(LATCH, 1.0)]);
        press(&mut p, WET_FS, 0.8);
        assert!(p.freeze, "latched freeze stays on");
        press(&mut p, WET_FS, 0.8);
        assert!(!p.freeze);
    }

    #[test]
    fn looper_plays_back_what_it_heard() {
        // Wet off so the loop is just the input; Tape at 1x.
        let mut p = pedal(&[(MIX, 1.0), (CLOCK, 1.0), (LOOP_MODIFY, 0.69)]);
        press(&mut p, WET_FS, 0.05);
        assert!(!p.wet_on);
        let n = (SR * 2.5) as usize;
        let (mut l, mut r) = (tone(n, 220.0), tone(n, 220.0));
        run(&mut p, &mut l, &mut r);
        press(&mut p, LOOP_FS, 0.05);
        assert!(p.playing);
        let (l, _) = silence(&mut p, (SR * 1.5) as usize);
        let level = rms(&l[4_800..]);
        assert!(level > 0.12, "loop playback rms {level}");
        // Tap again: back to listening, output silent.
        press(&mut p, LOOP_FS, 0.05);
        assert!(!p.playing);
        let (l, _) = silence(&mut p, (SR * 0.3) as usize);
        assert!(rms(&l[4_800..]) < 1e-3);
    }

    #[test]
    fn loop_length_follows_the_clock() {
        let mut p = pedal(&[(CLOCK, 1.0)]);
        p.start_playback();
        assert_eq!(p.loop_len, LOOP_TICKS as f32);
        let seconds = |p: &TidalMemory| p.loop_len / p.clock_hz;
        let at_64k = seconds(&p);
        p.set_param(CLOCK, 0.8); // 32 kHz
        silence(&mut p, 64);
        assert!((seconds(&p) / at_64k - 2.0).abs() < 1e-3);
        p.set_param(HALF_LOOP, 1.0);
        p.start_playback();
        assert_eq!(p.loop_len, (LOOP_TICKS / 2) as f32);
    }

    #[test]
    fn overdub_adds_clean_input_to_the_loop() {
        let mut p = pedal(&[(MIX, 1.0), (CLOCK, 1.0)]);
        press(&mut p, WET_FS, 0.05); // wet off
        silence(&mut p, (SR * 2.2) as usize); // record silence
        press(&mut p, LOOP_FS, 0.05); // play (silent loop)
        // Hold to overdub a tone for one second.
        p.set_param(LOOP_FS, 1.0);
        silence(&mut p, (SR * 0.45) as usize);
        assert!(p.overdub);
        let n = SR as usize;
        let (mut l, mut r) = (tone(n, 440.0), tone(n, 440.0));
        run(&mut p, &mut l, &mut r);
        p.set_param(LOOP_FS, 0.0);
        assert!(!p.overdub && p.playing);
        let (l, _) = silence(&mut p, (SR * 2.1) as usize);
        assert!(rms(&l) > 0.05, "overdubbed tone plays back: {}", rms(&l));
    }

    /// Strongest frequency between 100 Hz and 1 kHz (2 Hz steps).
    fn dominant(x: &[f32]) -> f32 {
        let mut best = (0.0, 0.0);
        let mut f = 100.0;
        while f < 1_000.0 {
            let (mut re, mut im) = (0.0f32, 0.0f32);
            for (i, v) in x.iter().enumerate() {
                let ph = 2.0 * PI * f * i as f32 / SR;
                re += v * ph.cos();
                im += v * ph.sin();
            }
            if re * re + im * im > best.1 {
                best = (f, re * re + im * im);
            }
            f += 2.0;
        }
        best.0
    }

    #[test]
    fn slip_pitch_steps() {
        let n = (SR * 1.0) as usize;
        let slip = |modify: f32, f: f32| {
            let mut p = pedal(&[
                (WET_MODE, 2.0),
                (MIX, 1.0),
                (WET_MODIFY, modify),
                (TIME, 0.2),
                (CLOCK, 1.0),
            ]);
            let (mut l, mut r) = (tone(n, f), tone(n, f));
            run(&mut p, &mut l, &mut r);
            dominant(&l[n / 2..])
        };
        let noon = slip(0.5, 440.0);
        assert!(
            (noon / 440.0 - 1.0).abs() < 0.02,
            "slip at noon keeps pitch: {noon}"
        );
        // Granular shifting splits the spectrum into sidebands at the slice
        // rate (here ~44 Hz either side), so allow for that.
        let up = slip(1.0, 220.0);
        assert!(
            (up / 440.0 - 1.0).abs() < 0.12,
            "slip full right is an octave up: {up}"
        );
        let rev = slip(0.0, 220.0);
        assert!(
            (rev / 440.0 - 1.0).abs() < 0.12,
            "slip full left is reverse at double speed: {rev}"
        );
    }

    #[test]
    fn dry_kill_and_mix_extremes() {
        let n = 4_800;
        let mut p = pedal(&[(MIX, 0.0)]);
        let (mut l, mut r) = (tone(n, 300.0), tone(n, 300.0));
        let orig = l.clone();
        run(&mut p, &mut l, &mut r);
        assert!(
            l.iter().zip(&orig).all(|(a, b)| (a - b).abs() < 1e-5),
            "mix full left is dry"
        );
        let mut p = pedal(&[(MIX, 0.0), (DRY_KILL, 1.0)]);
        let (mut l, mut r) = (tone(n, 300.0), tone(n, 300.0));
        run(&mut p, &mut l, &mut r);
        assert!(rms(&l) < 1e-4, "dry kill removes the dry signal");
    }

    #[test]
    fn bypass_keeps_the_loop() {
        let mut p = pedal(&[(CLOCK, 1.0)]);
        let n = (SR * 2.2) as usize;
        let (mut l, mut r) = (tone(n, 220.0), tone(n, 220.0));
        run(&mut p, &mut l, &mut r);
        p.bypass_finished();
        assert!(rms(&p.loop_buf[0].buf) > 0.05);
    }
}
