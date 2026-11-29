// SPDX-License-Identifier: GPL-3.0-or-later
//! WebAssembly bindings for the AudioWorklet.
//!
//! We deliberately use a tiny C-style ABI instead of `wasm-bindgen`:
//! AudioWorklet scopes lack APIs that generated glue code expects (e.g.
//! `TextDecoder`), and a handful of numeric exports is all the worklet needs.
//!
//! Memory model: one engine per WebAssembly instance (one per worklet node).
//! JavaScript writes input samples into the I/O buffers at `npl_io_ptr()`
//! (left / mono) and `npl_io_ptr_r()` (right), calls `npl_process_stereo(n)`
//! (or `npl_process(n)` for mono), and reads the result back from the same
//! buffers.

use core::cell::RefCell;
use npl_engine::Engine;
use npl_pedals::{REGISTRY, Scale, Unit, ValueDisplay};

/// Largest block `npl_process` accepts. AudioWorklet uses 128.
pub const MAX_BLOCK: usize = 1024;

struct State {
    engine: Engine,
    io: Vec<f32>,
    io_r: Vec<f32>,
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
            io_r: vec![0.0; MAX_BLOCK],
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
        let State { engine, io, .. } = s;
        engine.process(&mut io[..n]);
    });
}

/// Pointer to the right-channel I/O buffer (`MAX_BLOCK` f32 samples), or null before init.
#[unsafe(no_mangle)]
pub extern "C" fn npl_io_ptr_r() -> *mut f32 {
    with_state(|s| s.io_r.as_mut_ptr()).unwrap_or(core::ptr::null_mut())
}

/// Process the first `len` samples of both I/O buffers in place (stereo).
#[unsafe(no_mangle)]
pub extern "C" fn npl_process_stereo(len: u32) {
    with_state(|s| {
        let n = (len as usize).min(MAX_BLOCK);
        let State { engine, io, io_r } = s;
        engine.process_stereo(&mut io[..n], &mut io_r[..n]);
    });
}

/// Number of status lights of the pedal in `slot`.
#[unsafe(no_mangle)]
pub extern "C" fn npl_indicator_count(slot: u32) -> u32 {
    with_state(|s| s.engine.indicator_count(slot as usize) as u32).unwrap_or(0)
}

/// Value (0..1) of status light `index` of the pedal in `slot`.
#[unsafe(no_mangle)]
pub extern "C" fn npl_indicator(slot: u32, index: u32) -> f32 {
    with_state(|s| s.engine.indicator(slot as usize, index as usize)).unwrap_or(0.0)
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
/// "id", "name", "min", "max", "default", "unit", "group", "options", "display" }],
/// "indicators": [names], "presetsBy": param id | null }]`
///
/// `display` is null (format by unit) or one of
/// `{"kind":"dial","from","to"}`,
/// `{"kind":"byChoice","choice":id,"scales":[{"kind":"power","lo","hi","curve","unit"} | {"kind":"exp","lo","hi","unit"}]}`,
/// `{"kind":"detents","values":[..],"unit","glide":switch id | null}`.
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
                "{{\"index\":{j},\"id\":{},\"name\":{},\"min\":{},\"max\":{},\"default\":{},\"unit\":{},\"group\":{},\"options\":{},\"display\":{}}}",
                json_str(p.id),
                json_str(p.name),
                json_num(p.min),
                json_num(p.max),
                json_num(p.default),
                json_str(unit_str(p.unit)),
                json_str(p.group),
                json_list(p.options),
                display_json(&p.display)
            ));
        }
        out.push_str(&format!(
            "],\"indicators\":{},\"presetsBy\":{}}}",
            json_list(d.indicators),
            d.presets_by.map_or_else(|| "null".to_string(), json_str)
        ));
    }
    out.push(']');
    out
}

fn display_json(d: &ValueDisplay) -> String {
    match *d {
        ValueDisplay::Auto => "null".into(),
        ValueDisplay::Dial { from, to } => format!(
            "{{\"kind\":\"dial\",\"from\":{},\"to\":{}}}",
            json_num(from),
            json_num(to)
        ),
        ValueDisplay::ByChoice { choice, scales } => {
            let inner: Vec<String> = scales.iter().map(scale_json).collect();
            format!(
                "{{\"kind\":\"byChoice\",\"choice\":{},\"scales\":[{}]}}",
                json_str(choice),
                inner.join(",")
            )
        }
        ValueDisplay::Detents {
            values,
            unit,
            glide,
        } => {
            let inner: Vec<String> = values.iter().map(|v| json_num(*v)).collect();
            format!(
                "{{\"kind\":\"detents\",\"values\":[{}],\"unit\":{},\"glide\":{}}}",
                inner.join(","),
                json_str(unit_str(unit)),
                glide.map_or_else(|| "null".to_string(), json_str)
            )
        }
    }
}

fn scale_json(s: &Scale) -> String {
    match *s {
        Scale::Power {
            lo,
            hi,
            curve,
            unit,
        } => format!(
            "{{\"kind\":\"power\",\"lo\":{},\"hi\":{},\"curve\":{},\"unit\":{}}}",
            json_num(lo),
            json_num(hi),
            json_num(curve),
            json_str(unit_str(unit))
        ),
        Scale::Exp { lo, hi, unit } => format!(
            "{{\"kind\":\"exp\",\"lo\":{},\"hi\":{},\"unit\":{}}}",
            json_num(lo),
            json_num(hi),
            json_str(unit_str(unit))
        ),
    }
}

fn json_list(items: &[&str]) -> String {
    let inner: Vec<String> = items.iter().map(|s| json_str(s)).collect();
    format!("[{}]", inner.join(","))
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
    fn catalog_carries_display_hints() {
        let json = catalog_json();
        assert!(json.contains("\"display\":null"));
        assert!(json.contains("\"kind\":\"dial\",\"from\":1,\"to\":10"));
        assert!(json.contains("\"kind\":\"byChoice\",\"choice\":\"mode\""));
        assert!(json.contains("\"kind\":\"exp\",\"lo\":0.5,\"hi\":2,\"unit\":\"x\""));
        assert!(json.contains("\"kind\":\"detents\",\"values\":[2000,3000,4000,6000,8000,12000,16000,24000,32000,48000,64000],\"unit\":\"Hz\",\"glide\":\"smooth\""));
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
