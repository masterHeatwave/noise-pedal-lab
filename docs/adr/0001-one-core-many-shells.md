# ADR 0001: One Rust core, many shells

- **Status:** accepted
- **Date:** 2026-11-27

## Context

We want pedals that run in the browser today and natively (desktop app,
VST3/CLAP plugin) later, without writing the DSP twice. Browser audio runs in
an AudioWorklet; native audio runs in an OS or host callback.

## Decision

All sound-producing code lives in Rust crates with no browser, OS or threading
dependencies (`npl-dsp`, `npl-pedals`, `npl-engine`). Each platform is a thin
"shell" that only moves audio buffers and parameter values in and out:

- `npl-wasm` + `web/audio`: browser (AudioWorklet).
- `npl-desktop` (planned): Tauri + cpal, ASIO on Windows.
- `npl-plugin` (planned): nih-plug, VST3 + CLAP.

The WebAssembly boundary uses a minimal C-style ABI rather than wasm-bindgen,
because AudioWorklet scopes lack APIs that generated glue expects.

The web UI is SvelteKit, but all audio code lives in the framework-free
`web/audio` package so the UI framework stays replaceable.

## Consequences

- A pedal is written once and ships on every platform.
- The core must obey real-time rules everywhere (no allocation/locks/I/O in
  `process`), which tests enforce.
- Shells stay small; most changes touch only the core or the UI.
