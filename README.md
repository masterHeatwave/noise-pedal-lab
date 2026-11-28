# Noise Pedal Lab

Open-source noise and experimental guitar pedals that run in your browser.
Plug your guitar into your audio interface, open the app, and play.

> **Status:** early development (Phase 0). Expect rough edges and only a couple of pedals.

## How it works

One Rust DSP engine, many shells:

```text
crates/
  npl-dsp/      building blocks: filters, smoothers, waveshapers
  npl-pedals/   one module per pedal, all implementing the `Pedal` trait
  npl-engine/   the pedal chain, click-free bypass, parameter routing
  npl-wasm/     WebAssembly exports used by the browser's AudioWorklet
web/
  audio/        framework-free TypeScript audio layer (worklet, wasm loading)
  app/          SvelteKit UI (static site)
tools/
  render-cli/   render a WAV through any pedal (tests and tuning)
```

The browser runs the engine on its real-time audio thread (AudioWorklet).
Desktop and plugin (VST3/CLAP) builds of the same engine come later.

## Getting started

You need [Rust](https://rustup.rs) (via rustup), [Node.js](https://nodejs.org) 22+ and
[pnpm](https://pnpm.io). The pinned Rust version and the WebAssembly target are
installed automatically from `rust-toolchain.toml`.

On Windows without admin rights, or if you need to keep a different Node.js
version for other work, install a portable Node.js just for this project:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\setup-node.ps1
```

It goes into `.tools\node` (git-ignored) and only terminals opened in this
VS Code workspace use it. Then open a new terminal and continue below.

```bash
pnpm install          # JavaScript dependencies
pnpm dev              # builds npl.wasm, then starts the app at http://localhost:5173
```

Press **Start**, then either:

- play the built-in **demo track** (no hardware needed; see [CREDITS.md](CREDITS.md)),
- load your own audio file (WAV, MP3, OGG, FLAC; it never leaves your computer), or
- switch to **Live input** and connect your guitar through an audio interface (use headphones).

### Useful commands

| Command | What it does |
| --- | --- |
| `pnpm test:rust` | Run all Rust tests |
| `pnpm lint:rust` | `cargo fmt --check` + `clippy -D warnings` |
| `pnpm check` | Type-check the web packages |
| `pnpm build` | Production build of the web app into `web/app/build` |
| `cargo run -p render-cli -- --list` | List pedals and their parameters |
| `cargo run -p render-cli -- -p proto-fuzz --set fuzz=0.8 in.wav out.wav` | Render a file through a pedal |

## Latency

Browsers can't use ASIO, so total round-trip latency depends on your OS,
browser and interface (typically ~10-15 ms on macOS, ~20-40 ms on Windows).
The app shows the browser's own share. Native builds (planned) will go lower.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Pedals are *inspired by* real circuits
but use original names; no manufacturer names, logos or artwork.

## License

[GPL-3.0-or-later](LICENSE). Copyright © Noise Pedal Lab contributors.
Third-party assets (such as the demo track) keep their own licences; see [CREDITS.md](CREDITS.md).
