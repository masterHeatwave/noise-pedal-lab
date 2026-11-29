// SPDX-License-Identifier: GPL-3.0-or-later
// Turns parameter values into the labels a real pedal would print
// ("32 kHz", "4.6", "420 ms", "+6.0 dB"). Framework-free and generic: every
// pedal-specific rule comes from the `display` hint in the Rust descriptor
// (`ValueDisplay` in crates/npl-pedals/src/lib.rs), delivered in the catalog.

import type { ParamInfo, PedalInfo } from './index.ts';

/** Maps a 0..1 knob to a shown value (mirrors Rust `Scale`). */
export type Scale =
	| { kind: 'power'; lo: number; hi: number; curve: number; unit: string }
	| { kind: 'exp'; lo: number; hi: number; unit: string };

/** Formatting hint from the catalog; `null` means "format by unit" (mirrors Rust `ValueDisplay`). */
export type ValueDisplay =
	| null
	| { kind: 'dial'; from: number; to: number }
	| { kind: 'byChoice'; choice: string; scales: Scale[] }
	| { kind: 'detents'; values: number[]; unit: string; glide: string | null };

const clamp01 = (x: number) => (Number.isNaN(x) ? 0 : Math.min(1, Math.max(0, x)));

/** Shown value of a 0..1 knob on a scale (same maths as Rust `Scale::at`). */
export function scaleAt(s: Scale, knob: number): number {
	const k = clamp01(knob);
	return s.kind === 'power' ? s.lo + (s.hi - s.lo) * k ** s.curve : s.lo * (s.hi / s.lo) ** k;
}

/** Value selected by a detented knob (same maths as Rust `detent_value`). */
export function detentValue(values: readonly number[], knob: number, glide: boolean): number {
	const first = values[0];
	const last = values.at(-1);
	if (first === undefined || last === undefined) return 0;
	const k = clamp01(knob);
	if (glide) return first * (last / first) ** k;
	return values[Math.round(k * (values.length - 1))] ?? first;
}

const MINUS = '−';

/** Drop a trailing ".0" ("32.0" -> "32"). */
const trim = (s: string) => s.replace(/\.0+$/, '');

/** Format a value in a unit string from the catalog ('', 'dB', 'Hz', 'ms', 's', 'st', '%', 'x'). */
export function formatUnit(v: number, unit: string): string {
	if (!Number.isFinite(v)) return '–';
	switch (unit) {
		case '':
			// A plain 0..1 knob reads like a pedal dial numbered 0 to 10.
			return (v * 10).toFixed(1);
		case 'dB': {
			const s = Math.abs(v).toFixed(1);
			if (s === '0.0') return '0.0 dB';
			return `${v > 0 ? '+' : MINUS}${s} dB`;
		}
		case 'ms':
			if (v >= 1000) return `${(v / 1000).toFixed(2)} s`;
			if (v < 10) return `${v.toFixed(1)} ms`;
			return `${Math.round(v)} ms`;
		case 's':
			if (v < 1) return `${Math.round(v * 1000)} ms`;
			return `${v.toFixed(1)} s`;
		case 'Hz':
			if (v >= 1000) return `${trim((v / 1000).toFixed(1))} kHz`;
			if (v < 10) return `${v.toFixed(2)} Hz`;
			return `${v.toFixed(1)} Hz`;
		case 'st':
			return `${v.toFixed(1)} st`;
		case '%':
			return `${Math.round(v)}%`;
		case 'x':
			return `${v.toFixed(2)}×`;
		default:
			return `${v.toFixed(1)} ${unit}`;
	}
}

/**
 * The label for `param` of `pedal`, given the current values of all of the
 * pedal's params (by param index; missing entries fall back to defaults).
 */
export function formatParam(pedal: PedalInfo, param: ParamInfo, values: readonly number[]): string {
	const valueOf = (p: ParamInfo) => values[p.index] ?? p.default;
	const byId = (id: string) => pedal.params.find((p) => p.id === id);
	const v = valueOf(param);

	switch (param.unit) {
		case 'choice':
			return param.options[Math.round(v)] ?? String(Math.round(v));
		case 'switch':
			return v >= 0.5 ? 'On' : 'Off';
		case 'momentary':
			return v >= 0.5 ? 'Held' : '';
	}

	const d = param.display;
	switch (d?.kind) {
		case 'dial': {
			const t = (v - param.min) / (param.max - param.min);
			return (d.from + t * (d.to - d.from)).toFixed(1);
		}
		case 'byChoice': {
			const choice = byId(d.choice);
			const option = choice ? Math.round(valueOf(choice)) : 0;
			const scale = d.scales[option] ?? d.scales[0];
			if (scale) return formatUnit(scaleAt(scale, v), scale.unit);
			break;
		}
		case 'detents': {
			const glideParam = d.glide ? byId(d.glide) : undefined;
			const glide = glideParam ? valueOf(glideParam) >= 0.5 : false;
			return formatUnit(detentValue(d.values, v, glide), d.unit);
		}
	}
	return formatUnit(v, param.unit);
}
