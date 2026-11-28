# Echo Archive

A stereo multi-mode digital delay with tap tempo, multi-tap, reverse echo, a
30-second looper and one stored preset per mode. Inspired by classic
eight-mode stereo delays; the name and code are original.

## Controls

| Knob    | Echo modes                         | Multi Tap modes                  | Reverse Echo        | Loop                         |
| ------- | ---------------------------------- | -------------------------------- | ------------------- | ---------------------------- |
| Blend   | dry / wet (noon = both full)       | dry / wet                        | dry / wet           | dry / loop                   |
| Decay   | smear (300 ms + Mod: mod depth)    | level curve: first loud ↔ last loud | voices (1–25)    | full left = reverse, full right = forward |
| Filter  | low-pass ← flat (noon) → high-pass | same                             | same                | same                         |
| Repeats | feedback 0–99.99 %                 | number of repeats (1–30)         | feedback            | overdub level (left erases old layers) |
| Delay   | time within the mode's range       | spacing between repeats          | window length       | speed 0.5× – 2× (noon = 1×)  |

Delay ranges: 3 s modes 1.8–3150 ms · 1 s modes 0.6–1050 ms · 300 ms + Mod
0.2–350 ms · Reverse Echo 0.2–3150 ms.

## Modes

- **Echo · 3 s / 1 s**: classic repeats. Decay diffuses each repeat a little
  more, from crisp echoes to a reverberant wash.
- **Echo · 300 ms + Mod**: short delays with chorus-like modulation; Decay sets
  the depth. High Repeats can self-oscillate.
- **Multi Tap · 3 s / 1 s**: an exact number of repeats, evenly spaced. Decay at
  noon makes them all equal.
- **Multi Tap · 1 s + Rev**: as above; holding **Tap / Record** plays the last
  few seconds (up to 6) of your dry signal backwards.
- **Déjà Vu · Reverse Echo**: backwards echoes; Decay adds overlapping voices.
- **Déjà Vu · Loop**: a 30-second looper.

## Tap / Record

- Tap two or more times (short presses) to set the delay time; the last taps
  are averaged. Turning Delay afterwards overrides the tapped time.
- Hold for half a second to record a loop. Recording starts the moment you
  press; releasing ends it and playback starts. Hold again to overdub (the loop
  length stays the same).
- In echo and multi-tap modes the loop records the output (echoes included);
  in Loop mode it records your dry signal.
- With the pedal off, pressing Tap / Record erases the loop. Otherwise the loop
  is kept while the pedal is off.

## Lights

**Beat** blinks with the delay time (or the loop's beat), **Loop** is lit while a
loop is stored and blinks at its start, **Rec** shows recording (dim while it
is still deciding between a tap and a hold).

## Presets

Each mode has its own preset. Press **Preset** to load it; hold it for three
seconds to save the current knobs. Presets are stored in your browser.

## Stereo

A mono input (or identical left and right) gives ping-pong echoes that
alternate left, right, left… A true stereo input keeps each side separate.

## Rendering from the command line

```sh
# Echo 1 s with four taps at 0.4 s intervals, then a loop held from 6 to 7.5 s
cargo run -p render-cli -- -p echo-archive --set mode=1 --set repeats=0.5 \
  --at 1.0:tap=1 --at 1.05:tap=0 --at 1.4:tap=1 --at 1.45:tap=0 \
  --at 6:tap=1 --at 7.5:tap=0 in.wav out.wav
```
