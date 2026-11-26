// SPDX-License-Identifier: GPL-3.0-or-later
//! `npl-render`: process a WAV file through one or more pedals.
//!
//! ```text
//! npl-render --list
//! npl-render -p proto-fuzz --set fuzz=0.8 --set tone=0.4 in.wav out.wav
//! npl-render -p boost --set level=6 -p proto-fuzz in.wav out.wav
//! ```
//!
//! Input is mixed down to mono; output is 32-bit float mono at the input's rate.
//! `--set` applies to the most recent `-p`.

use npl_engine::Engine;
use std::process::ExitCode;

const BLOCK: usize = 512;

fn usage() -> &'static str {
    "usage: npl-render [--list] (-p <pedal-id> [--set <param>=<value>]...)... <in.wav> <out.wav>"
}

struct PedalArg {
    id: String,
    params: Vec<(String, f32)>,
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
                });
            }
            "--set" => {
                let kv = it.next().ok_or("--set needs param=value")?;
                let (k, v) = kv.split_once('=').ok_or("--set needs param=value")?;
                let v: f32 = v.parse().map_err(|_| format!("bad value in --set {kv}"))?;
                pedals
                    .last_mut()
                    .ok_or("--set must follow -p")?
                    .params
                    .push((k.to_string(), v));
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

    let mut mono: Vec<f32> = samples
        .chunks(channels)
        .map(|frame| frame.iter().sum::<f32>() / channels as f32)
        .collect();

    let mut engine = Engine::new(spec.sample_rate as f32, BLOCK);
    for p in &pedals {
        let slot = engine
            .add(&p.id)
            .map_err(|_| format!("unknown pedal '{}' (try --list)", p.id))?;
        let desc = engine.descriptor(slot).expect("slot just added");
        for (name, value) in &p.params {
            let index = desc
                .params
                .iter()
                .position(|d| d.id == name)
                .ok_or_else(|| format!("pedal '{}' has no param '{name}'", p.id))?;
            engine.set_param(slot, index, *value);
        }
    }
    // Let parameter smoothers settle on silence before the real audio.
    let mut warmup = vec![0.0f32; spec.sample_rate as usize / 10];
    engine.process(&mut warmup);

    engine.process(&mut mono);

    let out_spec = hound::WavSpec {
        channels: 1,
        sample_rate: spec.sample_rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer =
        hound::WavWriter::create(output, out_spec).map_err(|e| format!("{output}: {e}"))?;
    for s in mono {
        writer.write_sample(s).map_err(|e| e.to_string())?;
    }
    writer.finalize().map_err(|e| e.to_string())?;
    Ok(())
}

fn print_catalog() {
    for d in Engine::available() {
        println!("{}  ({})", d.id, d.name);
        println!("    {}", d.description);
        for p in d.params {
            println!(
                "    --set {}=<{}..{}>  default {} {}",
                p.id,
                p.min,
                p.max,
                p.default,
                p.unit.as_str()
            );
        }
    }
}
