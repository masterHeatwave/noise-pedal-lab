// SPDX-License-Identifier: GPL-3.0-or-later
//! Safety tests that run against every pedal in the registry.
//! A new pedal gets these for free as soon as it's registered.

use npl_pedals::{REGISTRY, Unit, ValueDisplay, create, detent_value};

const SR: f32 = 48_000.0;
const BLOCK: usize = 128;

/// Tiny deterministic PRNG so the tests need no dependencies.
struct Lcg(u32);
impl Lcg {
    fn next_f32(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as f32 / (1u32 << 24) as f32
    }
    fn bipolar(&mut self) -> f32 {
        self.next_f32() * 2.0 - 1.0
    }
}

#[test]
fn registry_ids_are_unique_and_params_are_sane() {
    let mut ids: Vec<_> = REGISTRY.iter().map(|(d, _)| d.id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), REGISTRY.len(), "duplicate pedal ids");

    for (d, _) in REGISTRY {
        for p in d.params {
            assert!(p.min < p.max, "{}.{}: min >= max", d.id, p.id);
            assert!(
                (p.min..=p.max).contains(&p.default),
                "{}.{}: default out of range",
                d.id,
                p.id
            );
        }
        assert!(create(d.id).is_some());
    }
}

#[test]
fn display_hints_point_at_real_params() {
    for (d, _) in REGISTRY {
        let find = |id: &str| d.params.iter().find(|p| p.id == id);
        for p in d.params {
            let what = format!("{}.{}", d.id, p.id);
            match p.display {
                ValueDisplay::Auto => {}
                ValueDisplay::Dial { from, to } => {
                    assert!(from < to, "{what}: dial from >= to");
                    assert!(
                        !matches!(p.unit, Unit::Choice | Unit::Switch | Unit::Momentary),
                        "{what}: dial on a non-knob"
                    );
                }
                ValueDisplay::ByChoice { choice, scales } => {
                    let c = find(choice).unwrap_or_else(|| panic!("{what}: no param {choice}"));
                    assert_eq!(c.unit, Unit::Choice, "{what}: {choice} is not a choice");
                    assert_eq!(
                        scales.len(),
                        c.options.len(),
                        "{what}: one scale per option"
                    );
                    assert_eq!(
                        (p.min, p.max),
                        (0.0, 1.0),
                        "{what}: scales expect a 0..1 knob"
                    );
                    for s in scales {
                        assert!(
                            s.at(0.0).is_finite() && s.at(1.0) > s.at(0.0),
                            "{what}: bad scale"
                        );
                    }
                }
                ValueDisplay::Detents { values, glide, .. } => {
                    assert!(values.len() >= 2, "{what}: needs two detents");
                    assert!(
                        values.windows(2).all(|w| w[0] < w[1]),
                        "{what}: detents must rise"
                    );
                    assert_eq!(
                        (p.min, p.max),
                        (0.0, 1.0),
                        "{what}: detents expect a 0..1 knob"
                    );
                    if let Some(g) = glide {
                        let s = find(g).unwrap_or_else(|| panic!("{what}: no param {g}"));
                        assert_eq!(s.unit, Unit::Switch, "{what}: {g} is not a switch");
                    }
                    assert_eq!(detent_value(values, 0.0, false), values[0]);
                    assert_eq!(detent_value(values, 1.0, true), *values.last().unwrap());
                }
            }
        }
    }
}

#[test]
fn every_pedal_stays_finite_and_bounded_under_abuse() {
    for (d, make) in REGISTRY {
        let mut pedal = make();
        pedal.prepare(SR, BLOCK);
        let mut rng = Lcg(0xC0FFEE);
        let mut buf = [0.0f32; BLOCK];

        for block in 0..2_000 {
            // Randomise every parameter, including out-of-range and NaN values.
            if block % 7 == 0 {
                for (i, p) in d.params.iter().enumerate() {
                    let v = match rng.next_f32() {
                        r if r < 0.05 => f32::NAN,
                        r if r < 0.15 => p.max * 10.0,
                        r if r < 0.25 => p.min * 10.0 - 1.0,
                        _ => p.min + rng.next_f32() * (p.max - p.min),
                    };
                    pedal.set_param(i, v);
                }
            }
            // Mix of silence, normal guitar-level noise and very hot input.
            // (+24 dB of boost on an input peaking at 8.0 legitimately reaches ~127.)
            let scale = match block % 3 {
                0 => 0.0,
                1 => 0.3,
                _ => 8.0,
            };
            for x in buf.iter_mut() {
                *x = rng.bipolar() * scale;
            }
            pedal.process(&mut buf);
            for (i, &y) in buf.iter().enumerate() {
                assert!(
                    y.is_finite(),
                    "{}: non-finite output at block {block} sample {i}",
                    d.id
                );
                assert!(
                    y.abs() < 1_000.0,
                    "{}: runaway output {y} at block {block}",
                    d.id
                );
            }
        }
    }
}

#[test]
fn every_pedal_is_silent_after_reset_with_silent_input() {
    for (d, make) in REGISTRY {
        let mut pedal = make();
        pedal.prepare(SR, BLOCK);
        let mut buf = [0.5f32; BLOCK];
        pedal.process(&mut buf);
        pedal.reset();
        let mut buf = [0.0f32; BLOCK];
        pedal.process(&mut buf);
        let peak = buf.iter().fold(0.0f32, |m, &y| m.max(y.abs()));
        assert!(
            peak < 1e-6,
            "{}: output {peak} from silence after reset",
            d.id
        );
    }
}

#[test]
fn every_pedal_handles_odd_block_sizes() {
    for (d, make) in REGISTRY {
        let mut pedal = make();
        pedal.prepare(SR, 1024);
        for len in [0usize, 1, 3, 127, 128, 129, 1024] {
            let mut buf = vec![0.1f32; len];
            pedal.process(&mut buf);
            assert!(
                buf.iter().all(|y| y.is_finite()),
                "{}: block size {len}",
                d.id
            );
        }
    }
}

#[test]
fn choice_params_have_matching_options_and_indicators_are_named() {
    use npl_pedals::Unit;
    for (d, _) in REGISTRY {
        for p in d.params {
            if p.unit == Unit::Choice {
                assert_eq!(
                    p.options.len(),
                    p.max as usize + 1,
                    "{}.{}: option count must match the range",
                    d.id,
                    p.id
                );
                assert_eq!(p.min, 0.0, "{}.{}: choices start at 0", d.id, p.id);
            } else {
                assert!(
                    p.options.is_empty(),
                    "{}.{}: options on a non-choice",
                    d.id,
                    p.id
                );
            }
        }
        if let Some(by) = d.presets_by {
            assert!(
                d.params
                    .iter()
                    .any(|p| p.id == by && p.unit == Unit::Choice),
                "{}: presets_by must name a choice param",
                d.id
            );
        }
        assert!(d.indicators.iter().all(|n| !n.is_empty()));
    }
}

#[test]
fn every_pedal_stays_finite_in_stereo_with_footswitch_abuse() {
    use npl_pedals::Unit;
    for (d, make) in REGISTRY {
        let mut pedal = make();
        pedal.prepare(SR, BLOCK);
        let mut rng = Lcg(0xBEEF);
        let mut left = [0.0f32; BLOCK];
        let mut right = [0.0f32; BLOCK];
        for block in 0..3_000 {
            if block % 5 == 0 {
                for (i, p) in d.params.iter().enumerate() {
                    let v = match p.unit {
                        // Press and release momentary buttons at random.
                        Unit::Momentary => (rng.next_f32() > 0.5) as u8 as f32,
                        _ if rng.next_f32() < 0.05 => f32::NAN,
                        _ => p.min + rng.next_f32() * (p.max - p.min),
                    };
                    pedal.set_param(i, v);
                }
            }
            if block % 400 == 0 {
                pedal.bypass_changed(block % 800 == 0);
            }
            let scale = [0.0, 0.3, 4.0][block % 3];
            let mono = block % 2 == 0;
            for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                *l = rng.bipolar() * scale;
                *r = if mono { *l } else { rng.bipolar() * scale };
            }
            pedal.process_stereo(&mut left, &mut right);
            for &y in left.iter().chain(right.iter()) {
                assert!(y.is_finite(), "{}: non-finite stereo output", d.id);
                assert!(y.abs() < 1_000.0, "{}: runaway stereo output {y}", d.id);
            }
            for i in 0..d.indicators.len() {
                let v = pedal.indicator(i);
                assert!((0.0..=1.0).contains(&v), "{}: indicator {i} = {v}", d.id);
            }
        }
    }
}
