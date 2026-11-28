// SPDX-License-Identifier: GPL-3.0-or-later
//! `npl-render`: process a WAV file through one or more pedals.
//!
//! ```text
//! npl-render --list
//! npl-render -p proto-fuzz --set fuzz=0.8 --set tone=0.4 in.wav out.wav
//! npl-render -p boost --set level=6 -p proto-fuzz in.wav out.wav
//! npl-render -p echo-archive --at 1.0:tap=1 --at 1.05:tap=0 --at 1.5:tap=1 --at 1.55:tap=0 in.wav out.wav
//! ```
//!
//! Output is 32-bit float stereo at the input's rate. A mono input feeds both
//! channels (so stereo pedals see "mono in", e.g. for ping-pong delays).
//! `--set` and `--at` apply to the most recent `-p`. `--at <seconds>:<param>=<value>`
//! changes a parameter at a point in time (e.g. to press and release a
//! momentary footswitch).

use npl_engine::Engine;
use std::process::ExitCode;

const BLOCK: usize = 64;

fn usage() -> &'static str {
    "usage: npl-render [--list] (-p <pedal-id> [--set <param>=<value>]... [--at <sec>:<param>=<value>]...)... <in.wav> <out.wav>"
}

struct PedalArg {
    id: String,
    params: Vec<(String, f32)>,
    timed: Vec<(f64, String, f32)>,
}

fn main() -> ExitCode {
    match run(std::env::args().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}\n{}", usage());
            ExitCode::FAILURE
        }
    }
}

fn parse_kv(kv: &str) -> Result<(String, f32), String> {
    let (k, v) = kv.split_once('=').ok_or("expected param=value")?;
    let v: f32 = v.parse().map_err(|_| format!("bad value in {kv}"))?;
    Ok((k.to_string(), v))
}

fn run(args: Vec<String>) -> Result<(), String> {
    let mut pedals: Vec<PedalArg> = Vec::new();
    let mut files: Vec<String> = Vec::new();
    let mut it = args.into_iter();

    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--list" | "-l" => {
                print_catalog();
                return Ok(());
            }
            "-h" | "--help" => {
                println!("{}", usage());
                return Ok(());
            }
            "-p" | "--pedal" => {
                let id = it.next().ok_or("-p needs a pedal id")?;
                pedals.push(PedalArg {
                    id,
                    params: Vec::new(),
                    timed: Vec::new(),
                });
            }
            "--set" => {
                let kv = it.next().ok_or("--set needs param=value")?;
                let p = parse_kv(&kv)?;
                pedals
                    .last_mut()
                    .ok_or("--set must follow -p")?
                    .params
                    .push(p);
            }
            "--at" => {
                let spec = it.next().ok_or("--at needs <sec>:<param>=<value>")?;
                let (t, kv) = spec
                    .split_once(':')
                    .ok_or("--at needs <sec>:<param>=<value>")?;
                let t: f64 = t.parse().map_err(|_| format!("bad time in --at {spec}"))?;
                let (k, v) = parse_kv(kv)?;
                pedals
                    .last_mut()
                    .ok_or("--at must follow -p")?
                    .timed
                    .push((t, k, v));
            }
            _ => files.push(arg),
        }
    }

    let [input, output] = files.as_slice() else {
        return Err("expected an input and an output file".into());
    };

    let mut reader = hound::WavReader::open(input).map_err(|e| format!("{input}: {e}"))?;
    let spec = reader.spec();
    let channels = spec.channels as usize;
    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().collect::<Result<_, _>>(),
        hound::SampleFormat::Int => {
            let scale = 1.0 / (1u64 << (spec.bits_per_sample - 1)) as f32;
            reader
                .samples::<i32>()
                .map(|s| s.map(|v| v as f32 * scale))
                .collect::<Result<_, _>>()
        }
    }
    .map_err(|e| format!("{input}: {e}"))?;

    let frames = samples.len() / channels.max(1);
    let mut left = Vec::with_capacity(frames);
    let mut right = Vec::with_capacity(frames);
    for frame in samples.chunks(channels) {
        let l = frame[0];
        let r = if channels > 1 { frame[1] } else { l };
        left.push(l);
        right.push(r);
    }

    let sr = spec.sample_rate as f32;
    let mut engine = Engine::new(sr, BLOCK);
    // (sample index, slot, param index, value)
    let mut events: Vec<(usize, usize, usize, f32)> = Vec::new();
    for p in &pedals {
        let slot = engine
            .add(&p.id)
            .map_err(|_| format!("unknown pedal '{}' (try --list)", p.id))?;
        let desc = engine.descriptor(slot).expect("slot just added");
        let index_of = |name: &str| {
            desc.params
                .iter()
                .position(|d| d.id == name)
                .ok_or_else(|| format!("pedal '{}' has no param '{name}'", p.id))
        };
        for (name, value) in &p.params {
            engine.set_param(slot, index_of(name)?, *value);
        }
        for (t, name, value) in &p.timed {
            events.push(((t * sr as f64) as usize, slot, index_of(name)?, *value));
        }
    }
    events.sort_by_key(|e| e.0);

    // Let parameter smoothers settle on silence before the real audio.
    let warm = spec.sample_rate as usize / 10;
    let (mut wl, mut wr) = (vec![0.0f32; warm], vec![0.0f32; warm]);
    engine.process_stereo(&mut wl, &mut wr);

    // Process in blocks, applying timed events at block boundaries.
    let mut pos = 0;
    let mut next = 0;
    while pos < frames {
        while next < events.len() && events[next].0 <= pos {
            let (_, slot, param, value) = events[next];
            engine.set_param(slot, param, value);
            next += 1;
        }
        let mut end = (pos + BLOCK).min(frames);
        if next < events.len() {
            end = end.min(events[next].0.max(pos + 1));
        }
        engine.process_stereo(&mut left[pos..end], &mut right[pos..end]);
        pos = end;
    }

    let out_spec = hound::WavSpec {
        channels: 2,
        sample_rate: spec.sample_rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer =
        hound::WavWriter::create(output, out_spec).map_err(|e| format!("{output}: {e}"))?;
    for (l, r) in left.iter().zip(&right) {
        writer.write_sample(*l).map_err(|e| e.to_string())?;
        writer.write_sample(*r).map_err(|e| e.to_string())?;
    }
    writer.finalize().map_err(|e| e.to_string())?;
    Ok(())
}

fn print_catalog() {
    for d in Engine::available() {
        println!("{}  ({})", d.id, d.name);
        println!("    {}", d.description);
        for p in d.params {
            if p.options.is_empty() {
                println!(
                    "    --set {}=<{}..{}>  default {} {}",
                    p.id,
                    p.min,
                    p.max,
                    p.default,
                    p.unit.as_str()
                );
            } else {
                let opts: Vec<String> = p
                    .options
                    .iter()
                    .enumerate()
                    .map(|(i, o)| format!("{i}={o}"))
                    .collect();
                println!(
                    "    --set {}=<{}>  default {}",
                    p.id,
                    opts.join(", "),
                    p.default
                );
            }
        }
        if !d.indicators.is_empty() {
            println!("    indicators: {}", d.indicators.join(", "));
        }
    }
}
