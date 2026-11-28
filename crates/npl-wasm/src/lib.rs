// SPDX-License-Identifier: GPL-3.0-or-later
//! WebAssembly bindings for the AudioWorklet.
//!
//! We deliberately use a tiny C-style ABI instead of `wasm-bindgen`:
//! AudioWorklet scopes lack APIs that generated glue code expects (e.g.
//! `TextDecoder`), and a handful of numeric exports is all the worklet needs.
//!
//! Memory model: one engine per WebAssembly instance (one per worklet node).
//! JavaScript writes input samples into the I/O buffer at `npl_io_ptr()`,
//! calls `npl_process(n)`, and reads the processed samples back from the
//! same buffer.

use core::cell::RefCell;
use npl_engine::Engine;
use npl_pedals::{REGISTRY, Unit};

/// Largest block `npl_process` accepts. AudioWorklet uses 128.
pub const MAX_BLOCK: usize = 1024;

struct State {
    engine: Engine,
    io: Vec<f32>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    static CATALOG: String = catalog_json();
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.borrow_mut().as_mut().map(f))
}

/// Create (or re-create) the engine. Must be called before anything else
/// except the catalog functions. Returns 0 on success.
#[unsafe(no_mangle)]
pub extern "C" fn npl_init(sample_rate: f32) -> i32 {
    if !(sample_rate.is_finite() && sample_rate > 0.0) {
        return -1;
    }
    STATE.with(|s| {
        *s.borrow_mut() = Some(State {
            engine: Engine::new(sample_rate, MAX_BLOCK),
            io: vec![0.0; MAX_BLOCK],
        });
    });
    0
}

/// Pointer to the shared I/O buffer (`MAX_BLOCK` f32 samples), or null before init.
#[unsafe(no_mangle)]
pub extern "C" fn npl_io_ptr() -> *mut f32 {
    with_state(|s| s.io.as_mut_ptr()).unwrap_or(core::ptr::null_mut())
}

#[unsafe(no_mangle)]
pub extern "C" fn npl_max_block() -> u32 {
    MAX_BLOCK as u32
}

/// Process the first `len` samples of the I/O buffer in place.
#[unsafe(no_mangle)]
pub extern "C" fn npl_process(len: u32) {
    with_state(|s| {
        let n = (len as usize).min(MAX_BLOCK);
        let State { engine, io } = s;
        engine.process(&mut io[..n]);
    });
}

/// Append a pedal by registry index. Returns the new slot index, or -1.
#[unsafe(no_mangle)]
pub extern "C" fn npl_add_pedal(registry_index: u32) -> i32 {
    with_state(|s| {
        s.engine
            .add_by_index(registry_index as usize)
            .map_or(-1, |slot| slot as i32)
    })
    .unwrap_or(-1)
}

/// Remove the pedal in `slot`. Returns 0 on success, -1 otherwise.
#[unsafe(no_mangle)]
pub extern "C" fn npl_remove_pedal(slot: u32) -> i32 {
    with_state(|s| s.engine.remove(slot as usize).map_or(-1, |_| 0)).unwrap_or(-1)
}

#[unsafe(no_mangle)]
pub extern "C" fn npl_set_param(slot: u32, param: u32, value: f32) {
    with_state(|s| s.engine.set_param(slot as usize, param as usize, value));
}

#[unsafe(no_mangle)]
pub extern "C" fn npl_set_bypass(slot: u32, bypassed: u32) {
    with_state(|s| s.engine.set_bypass(slot as usize, bypassed != 0));
}

/// Pointer to a UTF-8 JSON description of every available pedal.
/// Valid for the lifetime of the instance. Read `npl_catalog_len()` bytes.
#[unsafe(no_mangle)]
pub extern "C" fn npl_catalog_ptr() -> *const u8 {
    CATALOG.with(|c| c.as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn npl_catalog_len() -> u32 {
    CATALOG.with(|c| c.len() as u32)
}

/// Build the catalog JSON by hand (no serde, keeps the .wasm small).
///
/// Shape: `[{ "index", "id", "name", "description", "params": [{ "index",
/// "id", "name", "min", "max", "default", "unit", "group" }] }]`
pub fn catalog_json() -> String {
    let mut out = String::from("[");
    for (i, (d, _)) in REGISTRY.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&format!(
            "{{\"index\":{i},\"id\":{},\"name\":{},\"description\":{},\"params\":[",
            json_str(d.id),
            json_str(d.name),
            json_str(d.description)
        ));
        for (j, p) in d.params.iter().enumerate() {
            if j > 0 {
                out.push(',');
            }
            out.push_str(&format!(
                "{{\"index\":{j},\"id\":{},\"name\":{},\"min\":{},\"max\":{},\"default\":{},\"unit\":{},\"group\":{}}}",
                json_str(p.id),
                json_str(p.name),
                json_num(p.min),
                json_num(p.max),
                json_num(p.default),
                json_str(unit_str(p.unit)),
                json_str(p.group)
            ));
        }
        out.push_str("]}");
    }
    out.push(']');
    out
}

fn unit_str(u: Unit) -> &'static str {
    u.as_str()
}

fn json_num(x: f32) -> String {
    if x.is_finite() {
        format!("{x}")
    } else {
        "0".into()
    }
}

fn json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_lists_every_pedal() {
        let json = catalog_json();
        assert!(json.starts_with('[') && json.ends_with(']'));
        for (d, _) in REGISTRY {
            assert!(json.contains(&format!("\"id\":\"{}\"", d.id)));
        }
    }

    #[test]
    fn json_strings_are_escaped() {
        assert_eq!(json_str("a\"b\\c"), "\"a\\\"b\\\\c\"");
    }

    #[test]
    fn abi_round_trip() {
        assert_eq!(npl_init(48_000.0), 0);
        let slot = npl_add_pedal(0);
        assert_eq!(slot, 0);
        npl_set_param(0, 0, 6.0);
        let ptr = npl_io_ptr();
        assert!(!ptr.is_null());
        // SAFETY: ptr points to MAX_BLOCK initialised f32s owned by STATE.
        let io = unsafe { core::slice::from_raw_parts_mut(ptr, MAX_BLOCK) };
        for _ in 0..500 {
            io[..128].fill(0.5);
            npl_process(128);
        }
        let io = unsafe { core::slice::from_raw_parts(ptr, MAX_BLOCK) };
        assert!((io[127] - 0.5 * 1.995).abs() < 1e-2, "got {}", io[127]);
        assert_eq!(npl_remove_pedal(0), 0);
        assert_eq!(npl_remove_pedal(0), -1);
        assert_eq!(npl_init(f32::NAN), -1);
    }
}
