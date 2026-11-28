//! Electric bass synthesizer (digital waveguide) for a test sample.
//! Single-file, no dependencies: `rustc -O main.rs && ./main out.wav`
//!
//! Realism ingredients:
//! - fractional delay (cubic Lagrange) so pitch is exact and can slide smoothly;
//! - frequency-dependent loss (lows ring, highs die fast);
//! - pick excitation injected at the pick position, read at the bridge pickup
//!   position (the comb filtering that makes a bass sound like a bass);
//! - tension modulation: hard notes start slightly sharp and settle;
//! - articulations: slides, palm mutes, dead/ghost notes, damping at note-off,
//!   fret noise on slides, humanised timing and velocity;
//! - pickup resonance, parallel clean + driven amp, bass-cab EQ, all at 96 kHz.

use std::f64::consts::PI;
use std::fs::File;
use std::io::Write;

const FS: f64 = 96_000.0;
const OUT_FS: u32 = 48_000;

// ---------------------------------------------------------------- utilities
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
    fn bi(&mut self) -> f64 {
        self.next() * 2.0 - 1.0
    }
    fn gauss(&mut self) -> f64 {
        (0..4).map(|_| self.bi()).sum::<f64>() * 0.5
    }
}

#[derive(Clone, Copy, Default)]
struct Biquad {
    b0: f64, b1: f64, b2: f64, a1: f64, a2: f64,
    z1: f64, z2: f64,
}
impl Biquad {
    fn new(b: [f64; 3], a: [f64; 3]) -> Self {
        Biquad { b0: b[0] / a[0], b1: b[1] / a[0], b2: b[2] / a[0], a1: a[1] / a[0], a2: a[2] / a[0], z1: 0.0, z2: 0.0 }
    }
    // RBJ cookbook
    fn lowpass(f: f64, q: f64) -> Self {
        let w = 2.0 * PI * f / FS; let (s, c) = w.sin_cos(); let al = s / (2.0 * q);
        Self::new([(1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0], [1.0 + al, -2.0 * c, 1.0 - al])
    }
    fn highpass(f: f64, q: f64) -> Self {
        let w = 2.0 * PI * f / FS; let (s, c) = w.sin_cos(); let al = s / (2.0 * q);
        Self::new([(1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0], [1.0 + al, -2.0 * c, 1.0 - al])
    }
    fn peak(f: f64, q: f64, db: f64) -> Self {
        let a = 10f64.powf(db / 40.0); let w = 2.0 * PI * f / FS; let (s, c) = w.sin_cos(); let al = s / (2.0 * q);
        Self::new([1.0 + al * a, -2.0 * c, 1.0 - al * a], [1.0 + al / a, -2.0 * c, 1.0 - al / a])
    }
    fn tick(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

fn hz(midi: f64) -> f64 {
    440.0 * 2f64.powf((midi - 69.0) / 12.0)
}

// ---------------------------------------------------------------- the string
const BUF: usize = 1 << 14; // > longest period at 96 kHz (E1 = 2330 samples)

struct BassString {
    line: Vec<f64>,
    w: usize,
    period: f64,        // current delay (samples)
    target_period: f64, // for slides
    slide_coeff: f64,
    lp_state: f64,
    gain: f64,          // per-period loss
    damp: f64,          // loop lowpass amount (0 bright .. 1 dark)
    target_gain: f64,
    target_damp: f64,
    env_coeff: f64,
    energy: f64,
    tension: f64,
    pickup_pos: f64,
}

impl BassString {
    fn new() -> Self {
        BassString {
            line: vec![0.0; BUF], w: 0, period: 1000.0, target_period: 1000.0, slide_coeff: 1.0,
            lp_state: 0.0, gain: 0.999, damp: 0.3, target_gain: 0.999, target_damp: 0.3,
            env_coeff: 1.0 - (-1.0 / (0.005 * FS)).exp(), energy: 0.0, tension: 0.0, pickup_pos: 0.11,
        }
    }

    fn read(&self, delay: f64) -> f64 {
        // cubic Lagrange interpolation, `delay` samples behind the write head
        let d = delay.max(2.0);
        let di = d.floor();
        let f = d - di;
        let i = self.w + BUF - di as usize;
        let x = |k: isize| self.line[((i as isize + k) as usize) & (BUF - 1)];
        let (xm1, x0, x1, x2) = (x(1), x(0), x(-1), x(-2));
        let c0 = -f * (f - 1.0) * (f - 2.0) / 6.0;
        let c1 = (f + 1.0) * (f - 1.0) * (f - 2.0) / 2.0;
        let c2 = -(f + 1.0) * f * (f - 2.0) / 2.0;
        let c3 = (f + 1.0) * f * (f - 1.0) / 6.0;
        c0 * xm1 + c1 * x0 + c2 * x1 + c3 * x2
    }

    /// Losses: t60 at low frequencies, `damp` sets how much faster highs decay.
    fn set_decay(&mut self, t60: f64, damp: f64, immediate: bool) {
        let g = 10f64.powf(-3.0 * self.period / (FS * t60));
        self.target_gain = g;
        self.target_damp = damp;
        if immediate {
            self.gain = g;
            self.damp = damp;
        }
    }

    fn set_pitch(&mut self, midi: f64, glide_s: f64) {
        // subtract the loop lowpass's ~phase delay (approx.) so tuning is right
        let p = FS / hz(midi);
        self.target_period = p;
        if glide_s <= 0.0 {
            self.period = p;
            self.slide_coeff = 1.0;
        } else {
            self.slide_coeff = 1.0 - (-1.0 / (glide_s * FS / 4.0)).exp();
        }
    }

    fn tick(&mut self, excite: f64) -> f64 {
        // glide pitch (in the log domain) and losses
        self.period *= (self.target_period / self.period).powf(self.slide_coeff);
        self.gain += (self.target_gain - self.gain) * 0.002;
        self.damp += (self.target_damp - self.damp) * 0.002;

        // tension modulation: loud string -> slightly shorter period (sharper)
        let eff = self.period * (1.0 - self.tension * self.energy);
        let lpd = self.damp / (1.0 - self.damp); // phase delay of the loop LP at low f
        let y = self.read(eff - lpd);
        self.lp_state = (1.0 - self.damp) * y + self.damp * self.lp_state;
        let v = self.gain * self.lp_state + excite;
        self.line[self.w] = v;
        self.w = (self.w + 1) & (BUF - 1);

        self.energy += (v.abs() - self.energy) * self.env_coeff;
        // two pickups (neck + bridge blend): each is a comb filter (the
        // difference of two taps a pickup-distance apart). The bridge one gives
        // the mid "growl", the neck one the round low end.
        let p = self.read(1.0);
        let bridge = p - self.read(1.0 + self.pickup_pos * self.period);
        let neck = p - self.read(1.0 + 0.24 * self.period);
        0.55 * neck + 0.45 * bridge
    }
}

// ---------------------------------------------------------------- score
#[derive(Clone, Copy, PartialEq)]
enum Art { Normal, Mute, Dead, Slide }

#[derive(Clone, Copy)]
struct Ev { t: f64, midi: f64, dur: f64, vel: f64, art: Art }

fn compose(rng: &mut Rng) -> (Vec<Ev>, f64) {
    let bpm = 112.0;
    let e = 60.0 / bpm / 2.0; // eighth
    let bar = 8.0 * e;
    let mut ev = Vec::new();
    let mut t = 0.0;
    let mut add = |ev: &mut Vec<Ev>, t: f64, midi: f64, dur: f64, vel: f64, art: Art, rng: &mut Rng| {
        ev.push(Ev { t: t + rng.gauss() * 0.004, midi, dur, vel: (vel * (1.0 + rng.gauss() * 0.06)).min(1.0), art });
    };
    // Standard tuning: E1=28 A1=33 D2=38 G2=43
    const E: f64 = 28.0;

    // Intro (8 bars): driving muted eighths, accents in a 3-3-2 grouping.
    for _ in 0..8 {
        for k in 0..8 {
            let acc = k == 0 || k == 3 || k == 6;
            add(&mut ev, t + k as f64 * e, E, e * 0.92, if acc { 0.85 } else { 0.55 }, if acc { Art::Normal } else { Art::Mute }, rng);
        }
        t += bar;
    }

    // Riff A (16 bars): chromatic, tense, with slides and octave pops.
    let riff = |v: usize| -> Vec<(f64, f64, Art, f64)> {
        // (midi, eighths, articulation, velocity)
        if v % 4 == 3 {
            vec![(E, 1.0, Art::Normal, 0.85), (E, 1.0, Art::Mute, 0.6), (E + 12.0, 1.0, Art::Normal, 0.8), (E, 1.0, Art::Dead, 0.5),
                 (E + 1.0, 1.0, Art::Normal, 0.8), (E + 2.0, 1.0, Art::Normal, 0.8), (E + 3.0, 2.0, Art::Slide, 0.85)]
        } else {
            vec![(E, 1.0, Art::Normal, 0.9), (E, 1.0, Art::Mute, 0.6), (E, 1.0, Art::Mute, 0.6), (E + 3.0, 1.0, Art::Slide, 0.85),
                 (E, 1.0, Art::Mute, 0.6), (E + 6.0, 1.0, Art::Normal, 0.8), (E + 5.0, 1.0, Art::Normal, 0.75), (E, 1.0, Art::Dead, 0.45)]
        }
    };
    for b in 0..16 {
        let mut k = 0.0;
        for (m, len, art, v) in riff(b) {
            add(&mut ev, t + k * e, m, len * e * 0.95, v, art, rng);
            k += len;
        }
        t += bar;
    }

    // B (12 bars): half-time, long notes with slides down, ghost notes between.
    let roots = [E + 5.0, E + 3.0, E + 1.0, E];
    for b in 0..12 {
        let r = roots[(b / 3) % 4];
        add(&mut ev, t, r, 3.0 * e, 0.95, Art::Normal, rng);
        add(&mut ev, t + 3.0 * e, r - 2.0, 1.0 * e, 0.8, Art::Slide, rng);
        add(&mut ev, t + 4.0 * e, r, 0.5 * e, 0.35, Art::Dead, rng);
        add(&mut ev, t + 5.0 * e, r + 7.0, 2.5 * e, 0.85, Art::Normal, rng);
        add(&mut ev, t + 7.5 * e, r, 0.5 * e, 0.35, Art::Dead, rng);
        t += bar;
    }

    // Build (12 bars): pedal on F (tense), then E, getting louder, octave jumps.
    for b in 0..12 {
        let root = if b < 8 { E + 1.0 } else { E };
        let v = 0.55 + 0.035 * b as f64;
        for k in 0..8 {
            let up = k == 3 || k == 7;
            add(&mut ev, t + k as f64 * e, if up { root + 12.0 } else { root }, e * 0.9, if up { v + 0.1 } else { v }, if k % 2 == 1 && !up { Art::Mute } else { Art::Normal }, rng);
        }
        t += bar;
    }

    // Riff A again, heavier (6 bars), then a slide down into a ringing low E.
    for b in 0..6 {
        let mut k = 0.0;
        for (m, len, art, v) in riff(b) {
            add(&mut ev, t + k * e, m, len * e * 0.95, (v * 1.1f64).min(1.0), art, rng);
            k += len;
        }
        t += bar;
    }
    add(&mut ev, t, E + 12.0, 2.0 * e, 1.0, Art::Normal, rng);
    add(&mut ev, t + 2.0 * e, E, 6.0, 0.9, Art::Slide, rng);
    (ev, t + 2.0 * e + 7.0)
}

// ---------------------------------------------------------------- render
fn main() {
    let path = std::env::args().nth(1).expect("usage: main out.wav");
    let mut rng = Rng(0x5EED_616);
    let (events, total) = compose(&mut rng);
    let n = (total * FS) as usize;

    let mut s = BassString::new();
    let mut out = vec![0.0f64; n];
    let mut next = 0usize;
    let mut excite_buf: Vec<f64> = Vec::new(); // pending excitation samples
    let mut excite_pos = 0usize;
    let mut note_off_at = usize::MAX;
    let mut cur_midi = 28.0;
    let mut fret_noise = 0.0f64;
    let mut fret_hp = Biquad::highpass(2500.0, 0.7);

    for i in 0..n {
        let t = i as f64 / FS;
        while next < events.len() && events[next].t <= t {
            let ev = events[next];
            next += 1;
            let slide = ev.art == Art::Slide;
            if slide {
                // legato slide from the current note: no new pluck, just glide
                let dist = (ev.midi - cur_midi).abs();
                s.set_pitch(ev.midi, 0.035 + 0.012 * dist);
                fret_noise = 0.02 * ev.vel * dist.min(6.0) / 6.0;
                // a light re-pick keeps energy up
                excite_buf = pick(&mut rng, s.target_period, ev.vel * 0.35, 0.3);
            } else {
                s.set_pitch(ev.midi, 0.0);
                let bright = match ev.art { Art::Mute => 0.15, Art::Dead => 0.1, _ => 0.35 + 0.4 * ev.vel };
                excite_buf = pick(&mut rng, s.target_period, ev.vel, bright);
            }
            excite_pos = 0;
            cur_midi = ev.midi;
            s.tension = 0.006 * ev.vel;
            s.pickup_pos = 0.10 + 0.01 * rng.next();
            match ev.art {
                Art::Mute => s.set_decay(0.18, 0.75, true),
                Art::Dead => s.set_decay(0.03, 0.85, true),
                _ => s.set_decay(5.5, 0.18, true),
            }
            note_off_at = i + (ev.dur * FS) as usize;
        }
        if i == note_off_at {
            // fingers damp the string (not instantly)
            s.set_decay(0.06, 0.6, false);
        }
        let ex = if excite_pos < excite_buf.len() { excite_pos += 1; excite_buf[excite_pos - 1] } else { 0.0 };
        let fn_ = fret_hp.tick(rng.bi()) * fret_noise;
        fret_noise *= 0.9995;
        out[i] = s.tick(ex) + fn_;
    }

    // Pickup + amp + cab, at 96 kHz.
    let mut pickup = Biquad::lowpass(3200.0, 1.6);
    let mut hp_in = Biquad::highpass(35.0, 0.7);
    let mut pre = Biquad::peak(900.0, 0.8, 3.0);
    let mut drive_lp = Biquad::lowpass(7000.0, 0.7);
    // Crossover like a real bass rig: clean lows, driven mids/highs.
    let mut clean_lp = [Biquad::lowpass(280.0, 0.707), Biquad::lowpass(280.0, 0.707)];
    let mut clean_shelf = Biquad::peak(80.0, 0.9, 3.0);
    let mut grit_hp = [Biquad::highpass(280.0, 0.707), Biquad::highpass(280.0, 0.707)];
    let mut cab = [Biquad::highpass(38.0, 0.8), Biquad::peak(120.0, 1.0, 2.5), Biquad::peak(700.0, 1.2, 2.0),
                   Biquad::peak(2400.0, 1.4, 3.5), Biquad::lowpass(4800.0, 0.9), Biquad::lowpass(5200.0, 0.6)];
    let di_only = std::env::args().nth(2).as_deref() == Some("di");
    let peak_in = out.iter().fold(0.0f64, |m, v| m.max(v.abs()));
    for v in out.iter_mut() {
        let x = hp_in.tick(pickup.tick(*v / peak_in));
        if di_only {
            // straight from the instrument: no amp, no cab
            *v = x;
            continue;
        }
        // parallel: clean low end + driven grind (typical bass rig)
        let mut lo = x;
        for f in clean_lp.iter_mut() { lo = f.tick(lo); }
        let lo = clean_shelf.tick(lo);
        let mut hi = x;
        for f in grit_hp.iter_mut() { hi = f.tick(hi); }
        let d = pre.tick(hi) * 5.0;
        let grit = drive_lp.tick(((d + 0.15).tanh() - 0.15f64.tanh()) * 0.9);
        let mut y = 1.1 * lo + 0.32 * grit;
        for f in cab.iter_mut() {
            y = f.tick(y);
        }
        *v = y;
    }

    // 96k -> 48k: steep lowpass then decimate.
    let mut aa = [Biquad::lowpass(20_000.0, 0.54), Biquad::lowpass(20_000.0, 0.63), Biquad::lowpass(20_000.0, 0.92), Biquad::lowpass(20_000.0, 2.7)];
    let mut dec = Vec::with_capacity(n / 2);
    for (i, v) in out.iter().enumerate() {
        let mut y = *v;
        for f in aa.iter_mut() { y = f.tick(y); }
        if i % 2 == 0 { dec.push(y); }
    }
    // fade tail, normalise to -3 dBFS
    let fade = (1.5 * OUT_FS as f64) as usize;
    let len = dec.len();
    for k in 0..fade { dec[len - fade + k] *= (1.0 - k as f64 / fade as f64).powi(2); }
    let pk = dec.iter().fold(0.0f64, |m, v| m.max(v.abs()));
    let gain = 10f64.powf(-3.0 / 20.0) / pk;

    let mut f = File::create(&path).unwrap();
    let data_len = (len * 3) as u32;
    f.write_all(b"RIFF").unwrap();
    f.write_all(&(36 + data_len).to_le_bytes()).unwrap();
    f.write_all(b"WAVEfmt ").unwrap();
    f.write_all(&16u32.to_le_bytes()).unwrap();
    f.write_all(&1u16.to_le_bytes()).unwrap();
    f.write_all(&1u16.to_le_bytes()).unwrap();
    f.write_all(&OUT_FS.to_le_bytes()).unwrap();
    f.write_all(&(OUT_FS * 3).to_le_bytes()).unwrap();
    f.write_all(&3u16.to_le_bytes()).unwrap();
    f.write_all(&24u16.to_le_bytes()).unwrap();
    f.write_all(b"data").unwrap();
    f.write_all(&data_len.to_le_bytes()).unwrap();
    let mut bytes = Vec::with_capacity(len * 3);
    for v in dec {
        let s = ((v * gain).clamp(-1.0, 1.0) * 8_388_607.0).round() as i32;
        bytes.extend_from_slice(&s.to_le_bytes()[..3]);
    }
    f.write_all(&bytes).unwrap();
    let rms = (out.iter().map(|v| v * v).sum::<f64>() / n as f64).sqrt();
    println!("{path}: {:.1} s, {} notes, rms(pre-norm) {:.3}", len as f64 / OUT_FS as f64, events.len(), rms);
}

/// Pick excitation: a short asymmetric pulse (plectrum snap) plus a little
/// noise, lowpassed by brightness, injected at ~1/5 of the string (pick position comb).
fn pick(rng: &mut Rng, period: f64, vel: f64, bright: f64) -> Vec<f64> {
    let len = (period.min(FS / 40.0)) as usize;
    let mut e = vec![0.0; len];
    let pulse = (0.0004 + 0.0012 * (1.0 - bright)) * FS; // pulse width
    for (k, v) in e.iter_mut().enumerate() {
        let t = k as f64;
        let p = if t < pulse { (PI * t / pulse).sin() } else { 0.0 };
        *v = p + 0.15 * rng.bi() * (-t / (0.002 * FS)).exp();
    }
    // brightness lowpass
    let a = 0.08 + 0.6 * bright;
    let mut z = 0.0;
    for v in e.iter_mut() { z += a * (*v - z); *v = z; }
    // pick position comb
    let pp = ((0.2 + 0.03 * rng.next()) * period) as usize;
    let orig = e.clone();
    for k in pp..len { e[k] -= orig[k - pp]; }
    let pk = e.iter().fold(1e-9f64, |m, v| m.max(v.abs()));
    e.iter_mut().for_each(|v| *v *= vel / pk);
    e
}
