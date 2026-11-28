// SPDX-License-Identifier: GPL-3.0-or-later
//! The pedalboard: an ordered chain of pedals with click-free bypass.
//!
//! The engine is shared by every shell (browser, desktop app, plugin).
//! Structural changes (`add`, `remove`, `prepare`) may allocate and must not
//! run inside the audio callback; `process`, `set_param` and `set_bypass` are
//! real-time safe.

use npl_dsp::Smoother;
use npl_pedals::{Pedal, PedalDescriptor, REGISTRY};

/// Crossfade time for bypass switching.
const BYPASS_FADE_MS: f32 = 8.0;

struct Slot {
    pedal: Box<dyn Pedal>,
    /// 1.0 = effect on, 0.0 = bypassed.
    mix: Smoother,
}

impl core::fmt::Debug for Slot {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Slot")
            .field("pedal", &self.pedal.descriptor().id)
            .field("mix", &self.mix.target())
            .finish()
    }
}

/// An ordered chain of pedals.
#[derive(Debug)]
pub struct Engine {
    slots: Vec<Slot>,
    dry: Vec<f32>,
    dry_r: Vec<f32>,
    sample_rate: f32,
    max_block: usize,
}

/// Errors from structural engine operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineError {
    UnknownPedal,
    NoSuchSlot,
}

impl Engine {
    /// Create an empty engine. Allocates the scratch buffer for `max_block` samples.
    pub fn new(sample_rate: f32, max_block: usize) -> Self {
        Self {
            slots: Vec::with_capacity(16),
            dry: vec![0.0; max_block],
            dry_r: vec![0.0; max_block],
            sample_rate,
            max_block,
        }
    }

    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }

    pub fn max_block(&self) -> usize {
        self.max_block
    }

    /// All pedal models that can be added, in registry order.
    pub fn available() -> impl Iterator<Item = &'static PedalDescriptor> {
        REGISTRY.iter().map(|(d, _)| *d)
    }

    /// Re-prepare every pedal (sample rate or block size changed). Allocates.
    pub fn prepare(&mut self, sample_rate: f32, max_block: usize) {
        self.sample_rate = sample_rate;
        self.max_block = max_block;
        self.dry.resize(max_block, 0.0);
        self.dry_r.resize(max_block, 0.0);
        for slot in &mut self.slots {
            slot.pedal.prepare(sample_rate, max_block);
            slot.mix.prepare(sample_rate);
        }
    }

    /// Append a pedal by registry index. Returns its slot index. Allocates.
    pub fn add_by_index(&mut self, registry_index: usize) -> Result<usize, EngineError> {
        let (_, make) = REGISTRY
            .get(registry_index)
            .ok_or(EngineError::UnknownPedal)?;
        Ok(self.push(make()))
    }

    /// Append a pedal by its stable id. Returns its slot index. Allocates.
    pub fn add(&mut self, id: &str) -> Result<usize, EngineError> {
        let pedal = npl_pedals::create(id).ok_or(EngineError::UnknownPedal)?;
        Ok(self.push(pedal))
    }

    fn push(&mut self, mut pedal: Box<dyn Pedal>) -> usize {
        pedal.prepare(self.sample_rate, self.max_block);
        let mut mix = Smoother::new(1.0, BYPASS_FADE_MS);
        mix.prepare(self.sample_rate);
        self.slots.push(Slot { pedal, mix });
        self.slots.len() - 1
    }

    /// Remove the pedal in `slot`. Later slots shift down by one.
    pub fn remove(&mut self, slot: usize) -> Result<(), EngineError> {
        if slot >= self.slots.len() {
            return Err(EngineError::NoSuchSlot);
        }
        self.slots.remove(slot);
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// Descriptor of the pedal in `slot`.
    pub fn descriptor(&self, slot: usize) -> Option<&'static PedalDescriptor> {
        self.slots.get(slot).map(|s| s.pedal.descriptor())
    }

    /// Set a parameter. Real-time safe; invalid indices are ignored.
    pub fn set_param(&mut self, slot: usize, param: usize, value: f32) {
        if let Some(s) = self.slots.get_mut(slot) {
            s.pedal.set_param(param, value);
        }
    }

    /// Bypass or engage a pedal with a short crossfade. Real-time safe.
    pub fn set_bypass(&mut self, slot: usize, bypassed: bool) {
        if let Some(s) = self.slots.get_mut(slot) {
            let was_bypassed = s.mix.target() == 0.0;
            s.mix.set_target(if bypassed { 0.0 } else { 1.0 });
            if was_bypassed != bypassed {
                s.pedal.bypass_changed(bypassed);
            }
        }
    }

    /// Status light `index` of the pedal in `slot` (0.0 when out of range).
    pub fn indicator(&self, slot: usize, index: usize) -> f32 {
        self.slots
            .get(slot)
            .map_or(0.0, |s| s.pedal.indicator(index))
    }

    /// Number of status lights the pedal in `slot` exposes.
    pub fn indicator_count(&self, slot: usize) -> usize {
        self.slots
            .get(slot)
            .map_or(0, |s| s.pedal.descriptor().indicators.len())
    }

    pub fn is_bypassed(&self, slot: usize) -> bool {
        self.slots.get(slot).is_some_and(|s| s.mix.target() == 0.0)
    }

    /// Process a mono block in place. Real-time safe.
    ///
    /// Blocks longer than `max_block` are processed in chunks.
    pub fn process(&mut self, buf: &mut [f32]) {
        for chunk in buf.chunks_mut(self.max_block.max(1)) {
            self.process_chunk(chunk);
        }
    }

    fn process_chunk(&mut self, buf: &mut [f32]) {
        let n = buf.len();
        for slot in &mut self.slots {
            let fully_on = slot.mix.target() == 1.0 && slot.mix.is_settled();
            let fully_off = slot.mix.target() == 0.0 && slot.mix.is_settled();

            if fully_off {
                // Bypassed: skip the pedal entirely. `bypass_finished` ran when
                // the fade-out ended (normally a reset), so re-engaging starts clean.
                continue;
            }
            if fully_on {
                slot.pedal.process(buf);
                continue;
            }

            // Crossfading: dry + mix * (wet - dry).
            let dry = &mut self.dry[..n];
            dry.copy_from_slice(buf);
            slot.pedal.process(buf);
            for (y, &d) in buf.iter_mut().zip(dry.iter()) {
                let m = slot.mix.tick();
                *y = d + m * (*y - d);
            }
            if slot.mix.target() == 0.0 && slot.mix.is_settled() {
                slot.pedal.bypass_finished();
            }
        }
    }

    /// Process a stereo block in place (`left` and `right` must have equal
    /// length). Real-time safe. Mono pedals sum to mono internally.
    pub fn process_stereo(&mut self, left: &mut [f32], right: &mut [f32]) {
        let n = left.len().min(right.len());
        let step = self.max_block.max(1);
        let mut start = 0;
        while start < n {
            let end = (start + step).min(n);
            self.process_stereo_chunk(&mut left[start..end], &mut right[start..end]);
            start = end;
        }
    }

    fn process_stereo_chunk(&mut self, left: &mut [f32], right: &mut [f32]) {
        let n = left.len();
        for slot in &mut self.slots {
            let fully_on = slot.mix.target() == 1.0 && slot.mix.is_settled();
            let fully_off = slot.mix.target() == 0.0 && slot.mix.is_settled();
            if fully_off {
                continue;
            }
            if fully_on {
                slot.pedal.process_stereo(left, right);
                continue;
            }
            let dl = &mut self.dry[..n];
            let dr = &mut self.dry_r[..n];
            dl.copy_from_slice(left);
            dr.copy_from_slice(right);
            slot.pedal.process_stereo(left, right);
            for i in 0..n {
                let m = slot.mix.tick();
                left[i] = dl[i] + m * (left[i] - dl[i]);
                right[i] = dr[i] + m * (right[i] - dr[i]);
            }
            if slot.mix.target() == 0.0 && slot.mix.is_settled() {
                slot.pedal.bypass_finished();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    #[test]
    fn empty_engine_is_passthrough() {
        let mut e = Engine::new(SR, 128);
        let mut buf: Vec<f32> = (0..300).map(|i| (i as f32 * 0.01).sin()).collect();
        let expected = buf.clone();
        e.process(&mut buf);
        assert_eq!(buf, expected);
    }

    #[test]
    fn boost_applies_gain() {
        let mut e = Engine::new(SR, 128);
        let slot = e.add("boost").unwrap();
        e.set_param(slot, 0, 6.0);
        let mut buf = vec![0.5f32; 48_000];
        e.process(&mut buf);
        let last = *buf.last().unwrap();
        assert!((last - 0.5 * 1.995).abs() < 1e-3, "got {last}");
    }

    #[test]
    fn bypass_fades_to_dry() {
        let mut e = Engine::new(SR, 128);
        let slot = e.add("boost").unwrap();
        e.set_param(slot, 0, 12.0);
        let mut warm = vec![0.25f32; 4_800];
        e.process(&mut warm);

        e.set_bypass(slot, true);
        assert!(e.is_bypassed(slot));
        let mut buf = vec![0.25f32; 9_600];
        e.process(&mut buf);
        // No sudden jump at the start of the fade...
        assert!((buf[0] - warm[warm.len() - 1]).abs() < 0.01);
        // ...and fully dry at the end.
        assert!((buf[buf.len() - 1] - 0.25).abs() < 1e-4);
    }

    #[test]
    fn stereo_empty_engine_is_passthrough() {
        let mut e = Engine::new(SR, 128);
        let mut l: Vec<f32> = (0..300).map(|i| (i as f32 * 0.01).sin()).collect();
        let mut r: Vec<f32> = (0..300).map(|i| (i as f32 * 0.02).cos()).collect();
        let (el, er) = (l.clone(), r.clone());
        e.process_stereo(&mut l, &mut r);
        assert_eq!(l, el);
        assert_eq!(r, er);
    }

    #[test]
    fn mono_pedal_in_stereo_chain_outputs_equal_channels() {
        let mut e = Engine::new(SR, 64);
        e.add("boost").unwrap();
        let mut l = vec![0.4f32; 500];
        let mut r = vec![0.2f32; 500];
        e.process_stereo(&mut l, &mut r);
        assert_eq!(l, r);
        assert!((l[499] - 0.3).abs() < 1e-4);
    }

    #[test]
    fn unknown_pedal_is_an_error() {
        let mut e = Engine::new(SR, 128);
        assert_eq!(e.add("does-not-exist"), Err(EngineError::UnknownPedal));
        assert_eq!(e.add_by_index(9_999), Err(EngineError::UnknownPedal));
        assert_eq!(e.remove(0), Err(EngineError::NoSuchSlot));
    }

    #[test]
    fn large_blocks_are_chunked() {
        let mut e = Engine::new(SR, 64);
        e.add("proto-fuzz").unwrap();
        let mut buf = vec![0.1f32; 1_000];
        e.process(&mut buf);
        assert!(buf.iter().all(|y| y.is_finite()));
    }
}
