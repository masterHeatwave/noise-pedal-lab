# CLAUDE.md

Guidance for Claude (and any other contributor) working in this repository.
Keep it current: when the architecture or a convention changes, update this file in the same PR.

## What this is

**Noise Pedal Lab**: open-source noise and experimental guitar pedals that run in the browser.
A Rust DSP engine is compiled to WebAssembly and runs on the browser's real-time audio thread
(AudioWorklet). A SvelteKit app is the UI. Licence: GPL-3.0-or-later.

Pedals are *inspired by* real circuits but always use **original names**: no manufacturer names,
logos or artwork in code, UI or docs. Third-party audio needs a licence that allows redistribution
and an entry in `CREDITS.md`.

## Layout

```text
crates/
  npl-dsp/      DSP building blocks (no pedal knowledge)
  npl-pedals/   one file per pedal + the Pedal trait, descriptors and REGISTRY
  npl-engine/   the pedal chain: slots, click-free bypass, stereo, chunking
  npl-wasm/     C-style WebAssembly exports for the AudioWorklet (+ catalog JSON)
tools/
  render-cli/   WAV in, WAV out through any chain (tests, tuning, offline renders)
web/
  audio/        framework-free TypeScript audio layer: worklet.ts, protocol.ts, index.ts (Pedalboard),
                display.ts (value labels); tests in web/audio/test
  app/          SvelteKit UI (static site): +page.svelte, PedalCard.svelte, SamplePlayer.svelte
docs/
  adr/          architecture decision records
  pedals/       one user guide per pedal (<pedal-id>.md); docs/README.md is the index
scripts/        build-wasm.mjs (cargo build + copy + 512 KiB size budget), setup-node.ps1
```

Each crate only depends on the ones above it in this list (dsp → pedals → engine → wasm / render-cli).

## Commands

```bash
pnpm install                       # JS deps (pnpm 10.28.0, Node >= 22)
pnpm dev                           # build npl.wasm, then the app on http://localhost:5173
pnpm build                         # production build into web/app/build
pnpm test:rust                     # cargo test --workspace
pnpm lint:rust                     # cargo fmt --check + clippy -D warnings
pnpm check                         # svelte-check + tsc for web/audio and web/app
pnpm test:web                      # node --test for web/audio (value labels; Node >= 22.18 runs .ts)
cargo run -p render-cli -- --list  # pedals, params (choice options), indicators
cargo run -p render-cli -- -p echo-archive --set mode=1 --at 1.0:tap=1 --at 1.05:tap=0 in.wav out.wav
```

Rust is pinned in `rust-toolchain.toml` (1.97.0, rustfmt, clippy, `wasm32-unknown-unknown`).
CI (`.github/workflows/ci.yml`) runs fmt, clippy `-D warnings`, tests, the wasm build (size
budget), `pnpm check`, `pnpm test:web` and the app build on every PR; native tests on
Windows/macOS on pushes to main. `deploy-pages.yml` builds with `BASE_PATH=/<repo-name>` for GitHub Pages.
Optional git hooks: `lefthook.yml` (`pnpm dlx lefthook install`).

## The audio path

```text
input (live / sample) ─▶ AudioWorkletNode (2 ch) ─▶ worklet.ts ─▶ npl.wasm engine ─▶ speakers
           main thread: Svelte + Pedalboard ── postMessage ──▶ (params, bypass, add/remove)
                                             ◀── postMessage ── (meters + indicators every 16 blocks)
```

- The main thread fetches and **compiles** `npl.wasm` once (`loadEngine`), reads the catalog, and
  posts the `WebAssembly.Module` to the worklet, which instantiates it.
- `worklet.ts` keeps `Float32Array` views over wasm memory at `npl_io_ptr()` / `npl_io_ptr_r()`,
  copies the input in, calls `npl_process_stereo(n)`, copies the result out. Views are recreated
  if memory grows (`byteLength === 0`). Mono sources are up-mixed to two identical channels.
- Messages are typed in `web/audio/src/protocol.ts` (`ToWorklet`, `FromWorklet`).

### Rust API essentials (`crates/npl-pedals/src/lib.rs`)

```rust
pub trait Pedal: Send {
    fn descriptor(&self) -> &'static PedalDescriptor;
    fn prepare(&mut self, sample_rate: f32, max_block: usize); // may allocate
    fn reset(&mut self);
    fn set_param(&mut self, index: usize, value: f32);           // real-time safe
    fn process(&mut self, buf: &mut [f32]);                      // mono, in place
    fn process_stereo(&mut self, l: &mut [f32], r: &mut [f32]) { /* default: sum to mono */ }
    fn indicator(&self, index: usize) -> f32 { 0.0 }             // LEDs, 0..1
    fn bypass_changed(&mut self, _bypassed: bool) {}
    fn bypass_finished(&mut self) { self.reset() }               // loopers override to keep memory
}
```

- `ParamDescriptor { id, name, min, max, default, unit, group, options, display }`. `Unit`: Normalized,
  Decibels, Hertz, Percent, Milliseconds, Seconds, Semitones, Multiplier, Switch, Choice (value =
  option index), Momentary (1 while held). Helpers: `param()`, `switch()`, `choice()`, `momentary()`,
  `clamp_param()`, and `.shown(ValueDisplay::…)` to set a display hint in a `const`.
- `ValueDisplay` tells the UI how to label a value without changing it (presets stay compatible):
  `Auto` (by unit; Normalized reads as a 0–10 dial), `Dial { from, to }` (Velvet Amp 1–10),
  `ByChoice { choice, scales }` (meaning depends on a choice param, e.g. Echo Archive's Delay in
  ms per mode), `Detents { values, unit, glide }` (Tidal Memory's Clock, 2–64 kHz; `glide` = switch
  id that makes it continuous). `Scale::{Power, Exp}::at()` and `detent_value()` are the shared
  maths: **pedals must use them in their DSP** so the label is what you hear, and
  `web/audio/src/display.ts` mirrors them (tests on both sides).
- `PedalDescriptor { id, name, description, params, indicators, presets_by }`.
- `REGISTRY` order is the wasm registry index: **append new pedals at the end, never reorder**.
  Current order: boost, proto-fuzz, starve-machine, dark-matter-engine, echo-archive, velvet-amp,
  vox-machine, tidal-memory.
- Param and pedal `id`s are stable identifiers (presets depend on them): never rename once released.

### Engine (`crates/npl-engine`)

Ordered slots; `set_bypass` crossfades the slot's mix over 8 ms with a `Smoother`, calls
`bypass_changed` at once and `bypass_finished` when the fade ends. `process` / `process_stereo`
chunk blocks to `max_block`. `indicator(slot, i)` reads LEDs.

### WebAssembly ABI (`crates/npl-wasm`)

No wasm-bindgen (AudioWorklet scopes lack `TextDecoder`; only numbers cross). Exports:
`npl_init(sr)`, `npl_io_ptr()`, `npl_io_ptr_r()`, `npl_max_block()` (1024), `npl_process(n)`,
`npl_process_stereo(n)`, `npl_add_pedal(registry_index)`, `npl_remove_pedal(slot)`,
`npl_set_param(slot, param, value)`, `npl_set_bypass(slot, 0|1)`, `npl_indicator_count(slot)`,
`npl_indicator(slot, i)`, `npl_catalog_ptr()`, `npl_catalog_len()`. One engine per instance in a
`thread_local`. Catalog JSON: `[{index,id,name,description,params:[{index,id,name,min,max,default,unit,group,options,display}],indicators,presetsBy}]`;
`display` is null or `{kind:"dial"|"byChoice"|"detents",…}` (shape documented on `catalog_json`).

### DSP blocks (`crates/npl-dsp`)

`Smoother` (one-pole glide, `tick`, `snap`), `OnePoleLowpass/Highpass`, `DcBlocker`, `Svf`
(TPT, low/band/high), `Biquad` (RBJ cookbook: lp, hp, peaking, shelves), `ToneStack` (Yeh & Smith
TMB stack from component values), `DelayLine` (power-of-two ring, Hermite reads), `Lfo`,
`Oversampler2x` (31-tap halfband, 15 samples latency), `PitchShifter`, `SpaceReverb` (8-line FDN
with shimmer), `StarvedSupply`, `shaper::{soft_clip, hard_clip, asym_clip}`, `util::{map_log, sanitize, db_to_gain}`.

### Web app

- Svelte 5 runes, SvelteKit with `adapter-static` (`fallback: '404.html'`), Vite. Kit config lives
  inside the `sveltekit({...})` plugin call in `web/app/vite.config.ts`. `#lib/*` imports need the
  file extension (`'#lib/demo.ts'`).
- Dev server sends COOP/COEP headers; `host: 0.0.0.0` and `allowedHosts: ['.app.github.dev']` in Codespaces.
- `PedalCard.svelte` builds controls from descriptors (value labels via `formatParam` from
  `@npl/audio`): groups → fieldsets, `switch` → LED toggle, `choice` → LED radio banks (labels "Bank · Option" are grouped), `momentary` → hold button
  (pointer + keyboard), indicators → LEDs, `presetsBy` → Preset button (press = load, hold 3 s =
  save, `localStorage` key `npl:preset:<pedalId>:<optionIndex>`).
- `SamplePlayer.svelte` autoloads the demo track (`web/app/src/lib/demo.ts`) and shows its credit.

## Rules for code

1. **Real-time safety.** `process`, `process_stereo` and `set_param` never allocate, lock, block,
   log or do I/O. Allocate in `prepare`. The same applies to the worklet's `process()`.
2. **Everything stays finite and bounded.** `sanitize` feedback paths, soft-limit anything that
   recirculates, clamp params (`clamp_param` maps NaN to the default).
3. **Every pedal gets tests**: unit tests in its file for its behaviour, and it automatically runs
   the shared abuse tests in `crates/npl-pedals/tests/all_pedals.rs` (random/NaN params, hot input,
   silence after reset, odd block sizes, stereo + footswitch abuse, choice/indicator sanity).
4. **Adding a pedal**: new file in `npl-pedals/src`, `mod` + `pub use` + append to `REGISTRY`,
   tests, `docs/pedals/<id>.md` (+ a line in README.md and docs/README.md), display hints where a
   knob has a real-world meaning. The UI and catalog pick it up automatically.
5. Every source file starts with `// SPDX-License-Identifier: GPL-3.0-or-later`.
6. Before a PR: `cargo fmt --all`, `pnpm lint:rust`, `pnpm test:rust`, `pnpm check`, `pnpm test:web`, `pnpm build`.

## Git conventions

- Work on a feature branch (`feat/<name>`, `fix/<name>`, `docs/<name>`), open a PR into `main`.
- Conventional Commits with a scope: `feat(echo-archive): …`, `fix(app): …`. Avoid the word "chore".
- Never commit `samples/`, `.tools/`, `target/`, built `npl.wasm` (all git-ignored).
