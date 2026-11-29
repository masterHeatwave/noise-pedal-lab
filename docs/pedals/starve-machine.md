# Starve Machine

A sputtering, self-oscillating "industrial" fuzz, inspired by chip fuzzes
that are run on a weak, starved power supply. Expect insect buzz, helicopter
chop and notes that choke and restart. A behavioural model tuned by ear. The
name and code are original.

## Controls

| Control   | What it does |
| --------- | ------------ |
| Volume    | Output level in dB (−36 to +6 dB). It can get very loud; start low. |
| Primary   | Gain into the first clipping stage, 0–10. More gain, more saturation. |
| Secondary | Gain into the second stage, 0–10. Turned up, the internal feedback loop starts to sing on its own: a whistle that your playing pushes around. |
| Starve    | Weakens the virtual power supply, 0–10. At 0 the pedal is a healthy (if nasty) fuzz. Turning it up makes loud notes collapse; toward the top the "chip" drops out and restarts rhythmically (sputter), and the oscillation drops in pitch. |

## Tips

- **Gated fuzz**: Starve high, Primary high, Secondary low. Notes start
  fat and then break up into a spluttering gate.
- **Noise machine**: Secondary high, then play with your guitar's volume and
  tone knobs: the oscillation follows them.
- Hard picking drains the supply faster than soft playing, so your dynamics
  control the sputter.

## Inside

Input high-pass → (2x oversampled: primary gain → clip → secondary gain →
asymmetric clip, with a resonant band-pass feedback loop around it) → gate →
tone filter (6.5 kHz) → DC blocker → volume. The output current drains a
modelled power supply; its voltage sets the clipping headroom, the gate
(dropout and restart) and the pitch of the oscillation.
