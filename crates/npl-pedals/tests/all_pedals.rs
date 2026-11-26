// SPDX-License-Identifier: GPL-3.0-or-later
//! Safety tests that run against every pedal in the registry.
//! A new pedal gets these for free as soon as it's registered.

use npl_pedals::{REGISTRY, create};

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
