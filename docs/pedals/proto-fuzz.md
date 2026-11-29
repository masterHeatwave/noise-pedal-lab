# Proto Fuzz

A raw two-stage fuzz in the spirit of the classic germanium/silicon fuzz
boxes: thick, compressed and buzzy. It was the first real pedal in the lab,
a "grey-box" model built by ear rather than a full circuit model, so treat it
as a starting point. The name and code are original.

## Controls

| Control | What it does |
| ------- | ------------ |
| Fuzz    | How hard the clipping stages are driven, 0–10 (about +6 dB at 0 up to +54 dB at 10). Low settings give a gritty overdrive, high settings a saturated, sustaining fuzz. |
| Tone    | A low-pass filter after the clipping, 0–10 (from about 600 Hz, dark and woolly, to 8 kHz, bright and fizzy). |
| Level   | Output level in dB (−36 to +6 dB). The default of −12 dB keeps it close to the bypassed level. |

## Tips

- Roll your guitar's volume down for a cleaner, spitty sound; up for full fuzz.
- Tone around 4–6 is the sweet spot for chords; open it up for lead lines
  that need to cut.
- Put the Clean Boost in front of it for even more sustain.

## Inside

Input coupling high-pass (80 Hz) → drive → asymmetric soft clipper (the
uneven clipping adds even harmonics) → second clipping stage → tone low-pass
→ DC blocker → output level. Planned: oversampling and anti-aliasing around
the clippers, and a proper circuit model.
