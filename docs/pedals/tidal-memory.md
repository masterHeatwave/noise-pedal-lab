# Tidal Memory

A clock-driven stereo ambient sampler: a wet channel (reverb, delay or slip)
feeding an always-listening micro-looper. Inspired by a well-known
two-channel ambient looper; the name and code are original.

## The two channels

**Wet channel** (left side):

| Mode   | Time | Modify |
| ------ | ---- | ------ |
| Reverb | size and decay together (sweeping it bends the pitch a little) | smear: low = discrete echoes, high = dense wash |
| Delay  | delay time (changes are clean, no pitch bends) | feedback; the very top holds the repeats forever |
| Slip   | slice size: small = pitch shifter, large = phrases that trail behind | speed in semitone steps: noon = normal, right = up to 2x, left = reverse (1x–2x) |

Footswitch **Wet**: tap to turn the wet channel on or off. Hold to **freeze**
the current sound (it plays as long as you hold).

**Micro-looper** (right side). It is always listening, recording the last few
seconds of what you play (including the wet channel).

| Mode    | Length | Modify |
| ------- | ------ | ------ |
| Env     | slice size | sensitivity: while you play above the threshold, the current slice repeats |
| Tape    | shortens the loop from its start | speed in octave steps, either direction: 4x, 2x, 1x, 0.5x reverse, then 0.5x, 1x, 2x, 4x forward |
| Stretch | slice size | right = normal, towards noon = slower (pitch stays), noon = frozen on a moment, left of noon = backwards |

Footswitch **Loop**: tap to play back what it just heard as a loop. Tap
again to go back to listening (the next loop replaces it). Hold to
**overdub** your clean signal on top.

## Shared controls

- **Mix**: dry against the two channels.
- **Clock**: the sample rate both channels run at, in panel steps (2k, 3k,
  4k, 6k, 8k, 12k, 16k, 24k, 32k, 48k, 64k). Halving it halves the speed and
  pitch of everything, doubles every time and the loop length (about 2 s at
  64k, 4 s at 32k, 64 s at 2k), and gets grittier as it goes down.
- **Routing** (when both channels are on): **In**: the wet channel processes
  your playing only. **Loop + In**: both. **Loop**: only the loop.

## Options

Spread (stereo version of each mode), Smooth clock (no steps, glides),
Trails (the wet tail rings out after you switch it off), Latch holds (a hold
toggles freeze or overdub instead of lasting while held), No dub (the loop
keeps only what you're overdubbing now), Dry kill, Half loop length, Direct
micro-loop (hear the clean loop too when it goes through the wet channel),
Wet tone (hi-cut) and Overdub fade (old layers fade as you overdub).

Not modelled: MIDI, expression/CV, presets, knob ramping and the original
model's character option.

## Lights

**Wet** (on/off), **Freeze**, **Loop**: solid while playing, blinking fast
while overdubbing, and a short blink once per loop length while listening.
