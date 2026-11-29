# Dark Matter Engine

Three pedals in one box: a wobbly lo-fi delay, a huge shimmering space
reverb and a destructive fuzz, always in that order. Inspired by three-in-one
boxes built around a classic bucket-of-chips delay, a digital reverb chip and
a fuzz circuit. Each section has its own on/off switch. The name and code are
original.

## Controls

### Delay

| Control    | What it does |
| ---------- | ------------ |
| Delay      | Turns the section on or off (click-free). |
| Mix        | Level of the repeats against the dry signal, 0–10. |
| Time       | Delay time, 20 ms to 1 s. Repeats get darker and grittier as the time grows, like the chip's clock slowing down. |
| Feedback   | Number of repeats, 0–11.5. Past 10 the delay feeds back more than it loses and self-oscillates into a scream (it is held back by soft saturation, so it never explodes). |
| Speed      | Rate of the time modulation, 0.1–20 Hz. |
| Modulation | Depth of the wobble, 0–10: from subtle tape-like drift to seasick pitch bends. |

### Reverb

| Control  | What it does |
| -------- | ------------ |
| Reverb   | Turns the section on or off. |
| Mix      | Reverb level, 0–10. |
| Echo     | Decay time of the tail, 0.5 to 15 s. |
| Radiancy | How much pitch-shifted sound is fed back into the tail, 0–10: the shimmer. At 0 it is a plain (very big) reverb. |
| Pitch    | The shimmer interval, 0 to 7 semitones (7 = a fifth up). |

### Fuzz

| Control      | What it does |
| ------------ | ------------ |
| Fuzz         | Turns the section on or off (off by default). |
| Disintegrate | Output level of the fuzz in dB (−48 to 0 dB). The fuzz itself has fixed, very high gain; this keeps it in check. |

## Tips

- **Ambient pad**: Delay off, Reverb Echo 10 s or more, Radiancy 5–7,
  Pitch 7 st. Play slow chords.
- **Oscillation tricks**: Feedback above 10, then move Time while it screams.
- **Fuzz at the end** turns the whole wash into a wall of noise; drop
  Disintegrate first, then bring it up.

## Inside

Delay: dry + mix × repeats; the repeats are low-passed more as Time grows,
and two LFOs (a sine at Speed and a slow fixed triangle, like the hardware's
internal trimmer) modulate the time. Reverb: an 8-line feedback delay network
with modulation and a pitch shifter in the feedback path for shimmer. Fuzz:
very high gain into hard asymmetric clipping, 2x oversampled. Each section
crossfades when switched, and a fully off section is skipped.
