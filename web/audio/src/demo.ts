// SPDX-License-Identifier: GPL-3.0-or-later
// A synthesized "DI guitar" riff so people can try the pedals without an
// audio interface or a sample of their own.
//
// Uses Karplus-Strong plucked-string synthesis: a burst of filtered noise
// circulates in a short delay line whose length sets the pitch; averaging
// neighbouring samples on each pass makes it decay like a real string.

interface Note {
	/** Start time in beats. */
	beat: number;
	/** MIDI note numbers (several = a chord/power chord). */
	midi: number[];
	/** Length in beats before the note is muted. */
	length: number;
	/** Palm-muted notes decay much faster. */
	muted?: boolean;
}

const BPM = 112;

// Two bars of a simple drop-D style riff around low D/E, then a sustained power chord.
const RIFF: Note[] = [
	{ beat: 0, midi: [38, 45], length: 0.5, muted: true },
	{ beat: 0.5, midi: [38, 45], length: 0.5, muted: true },
	{ beat: 1, midi: [41, 48], length: 0.75 },
	{ beat: 2, midi: [38, 45], length: 0.5, muted: true },
	{ beat: 2.5, midi: [38, 45], length: 0.5, muted: true },
	{ beat: 3, midi: [43, 50], length: 0.5 },
	{ beat: 3.5, midi: [41, 48], length: 0.5 },
	{ beat: 4, midi: [38, 45], length: 0.5, muted: true },
	{ beat: 4.5, midi: [38, 45], length: 0.5, muted: true },
	{ beat: 5, midi: [46, 53], length: 0.75 },
	{ beat: 6, midi: [45, 52], length: 2 }
];
const TOTAL_BEATS = 8;

const midiToHz = (m: number) => 440 * 2 ** ((m - 69) / 12);

/** Deterministic PRNG so the demo sounds the same every time. */
function rng(seed: number) {
	let s = seed >>> 0;
	return () => {
		s = (Math.imul(s, 1664525) + 1013904223) >>> 0;
		return (s / 2 ** 32) * 2 - 1;
	};
}

function pluck(out: Float32Array, sampleRate: number, start: number, freq: number, length: number, muted: boolean, rand: () => number) {
	const period = Math.max(2, Math.round(sampleRate / freq));
	const line = new Float32Array(period);
	// Pick attack: noise, lowpassed a little so it isn't too bright.
	let prev = 0;
	for (let i = 0; i < period; i++) {
		prev = 0.6 * prev + 0.4 * rand();
		line[i] = prev;
	}
	const decay = muted ? 0.94 : 0.996;
	const end = Math.min(out.length, start + length);
	const releaseSamples = Math.round(0.02 * sampleRate);
	let idx = 0;
	for (let n = start; n < end; n++) {
		const next = (idx + 1) % period;
		const y = line[idx]!;
		line[idx] = decay * 0.5 * (y + line[next]!);
		idx = next;
		// Short fade at the end of the note (the player mutes the string).
		const tail = end - n;
		const gain = tail < releaseSamples ? tail / releaseSamples : 1;
		out[n]! += y * gain;
	}
}

/** Render the demo riff (mono) at the given sample rate. Peaks around -10 dBFS, like a DI signal. */
export function renderDemoRiff(sampleRate: number): Float32Array<ArrayBuffer> {
	const secondsPerBeat = 60 / BPM;
	const out = new Float32Array(Math.round(TOTAL_BEATS * secondsPerBeat * sampleRate));
	const rand = rng(616);
	for (const note of RIFF) {
		const start = Math.round(note.beat * secondsPerBeat * sampleRate);
		const length = Math.round(note.length * secondsPerBeat * sampleRate);
		note.midi.forEach((m, i) => {
			// Strum: each string a few ms after the previous one.
			const strum = Math.round(i * 0.006 * sampleRate);
			pluck(out, sampleRate, start + strum, midiToHz(m), length - strum, note.muted ?? false, rand);
		});
	}
	let peak = 0;
	for (const x of out) peak = Math.max(peak, Math.abs(x));
	const target = 0.32; // about -10 dBFS
	if (peak > 0) for (let i = 0; i < out.length; i++) out[i]! *= target / peak;
	return out;
}
