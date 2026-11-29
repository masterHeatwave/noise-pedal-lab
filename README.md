# Noise Pedal Lab

Open-source noise and experimental guitar pedals that run in your browser.
Plug your guitar into your audio interface, open the app, and play.

> **Status:** early development, but playable: eight pedals, a sample player and live
> input all work in the browser. Next up: rotary knobs, reordering pedals and saving/sharing
> whole boards. Expect rough edges, and expect the sounds to keep being tuned.

## Pedals

| Pedal | In one line | Guide |
| --- | --- | --- |
| **Clean Boost** | Transparent volume boost or cut, ±24 dB. | [boost](docs/pedals/boost.md) |
| **Proto Fuzz** | Raw two-stage fuzz: thick, compressed and buzzy. | [proto-fuzz](docs/pedals/proto-fuzz.md) |
| **Starve Machine** | Self-oscillating fuzz on a starved power supply that sputters and chokes. | [starve-machine](docs/pedals/starve-machine.md) |
| **Dark Matter Engine** | Wobbly lo-fi delay → shimmering space reverb → destructive fuzz. | [dark-matter-engine](docs/pedals/dark-matter-engine.md) |
| **Echo Archive** | Stereo 8-mode digital delay with tap tempo, reverse echo and a 30 s looper. | [echo-archive](docs/pedals/echo-archive.md) |
| **Velvet Amp** | Clean sixties tube combo with speaker cabinet; put it last. | [velvet-amp](docs/pedals/velvet-amp.md) |
| **Vox Machine** | 8-bit lo-fi pitch transposer: octaves, bends and an arpeggiator. | [vox-machine](docs/pedals/vox-machine.md) |
| **Tidal Memory** | Clock-driven stereo ambient sampler with an always-listening micro-looper. | [tidal-memory](docs/pedals/tidal-memory.md) |

All pedals are *inspired by* real circuits but are original designs with original names.
Every control shows its value the way a pedal would label it (dials 0–10, dB, ms/s, kHz).
More documentation: [docs/](docs/README.md) (pedal guides and architecture decision records) and
[CLAUDE.md](CLAUDE.md) (the technical handbook for contributors).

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

## Run it in GitHub Codespaces (easiest)

Nothing to install locally:

1. On the repository page, choose **Code → Codespaces → Create codespace on main**.
   The dev container installs the pinned Rust toolchain (with the WebAssembly target),
   Node 24 and pnpm, then runs `pnpm install`.
2. In the codespace terminal run:

   ```bash
   pnpm dev
   ```

3. Open the forwarded port **5173** (the *Ports* tab, or the pop-up). If your browser or
   network refuses `*.app.github.dev` URLs, open the codespace in VS Code desktop (Codespaces
   extension): it forwards the port to `http://localhost:5173` on your machine.

## Run it locally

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
| `pnpm test:web` | Unit tests for the web audio layer (value labels) |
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
