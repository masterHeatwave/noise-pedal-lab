# Vox Machine

A low-fidelity 8-bit pitch transposer, inspired by the cult "robot" pedals
that resynthesize your guitar through a tiny microcontroller. The name and
code are original.

## Controls

| Control | What it does |
| ------- | ------------ |
| Volume  | Output level (unity a little past noon). |
| Mode    | **Normal**: same pitch, through the 8-bit converter. **Octave Down** and **Octave Up**: synthetic octaves. **Arpeggiator**: the pitch steps through a sequence (root, fifth, octave, octave + fifth, two octaves and back). |
| Control | Fully clockwise is the mode's top pitch; turning it down bends the pitch lower (two octaves in Normal, one more octave in Octave Down, from an octave up to an octave down in Octave Up). In Arpeggiator it sets the speed, 1.5 to 16 steps per second. |

## Inside

Op-amp input buffer that rounds off into its rails (a hint of fuzz) →
anti-alias filter → 8-bit converter at 18 kHz with no dither → two-head
transposer → 8-bit DAC with sample-and-hold → analog reconstruction filter.
The grit comes from the converter; the reconstruction filter keeps it warm
rather than fizzy. Chords warble and glitch, as they should.
