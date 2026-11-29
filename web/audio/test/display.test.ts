// SPDX-License-Identifier: GPL-3.0-or-later
// Unit tests for the value labels. Run with `pnpm test:web` (Node's built-in
// test runner; Node >= 22.18 runs TypeScript directly).

import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { ParamInfo, PedalInfo } from '../src/index.ts';
import { detentValue, formatParam, formatUnit, scaleAt, type ValueDisplay } from '../src/display.ts';

function param(index: number, id: string, unit: string, min = 0, max = 1, display: ValueDisplay = null, options: string[] = []): ParamInfo {
	return { index, id, name: id, min, max, default: min, unit, group: '', options, display };
}

function pedal(params: ParamInfo[]): PedalInfo {
	return { index: 0, id: 't', name: 'T', description: '', params, indicators: [], presetsBy: null };
}

test('units read like pedal labels', () => {
	assert.equal(formatUnit(0.6, ''), '6.0');
	assert.equal(formatUnit(1.15, ''), '11.5');
	assert.equal(formatUnit(6, 'dB'), '+6.0 dB');
	assert.equal(formatUnit(-12, 'dB'), '−12.0 dB');
	assert.equal(formatUnit(-0.01, 'dB'), '0.0 dB');
	assert.equal(formatUnit(380, 'ms'), '380 ms');
	assert.equal(formatUnit(0.6, 'ms'), '0.6 ms');
	assert.equal(formatUnit(3150, 'ms'), '3.15 s');
	assert.equal(formatUnit(4, 's'), '4.0 s');
	assert.equal(formatUnit(0.5, 's'), '500 ms');
	assert.equal(formatUnit(0.8, 'Hz'), '0.80 Hz');
	assert.equal(formatUnit(32000, 'Hz'), '32 kHz');
	assert.equal(formatUnit(27_430, 'Hz'), '27.4 kHz');
	assert.equal(formatUnit(1, 'x'), '1.00×');
	assert.equal(formatUnit(Number.NaN, 'dB'), '–');
});

test('scales and detents use the same maths as Rust', () => {
	assert.equal(scaleAt({ kind: 'power', lo: 10, hi: 110, curve: 2, unit: 'ms' }, 0.5), 35);
	assert.ok(Math.abs(scaleAt({ kind: 'exp', lo: 0.5, hi: 2, unit: 'x' }, 0.5) - 1) < 1e-9);
	const steps = [2000, 3000, 4000, 6000, 8000, 12000, 16000, 24000, 32000, 48000, 64000];
	assert.equal(detentValue(steps, 0.8, false), 32000);
	assert.equal(detentValue(steps, 0.5, false), 12000);
	assert.equal(detentValue(steps, 0, true), 2000);
	assert.ok(Math.abs(detentValue(steps, 1, true) - 64000) < 1e-6);
	assert.equal(detentValue([], 0.5, false), 0);
});

test('dial maps min..max onto printed numbers', () => {
	const p = param(0, 'volume', '', 0, 10, { kind: 'dial', from: 1, to: 10 });
	const d = pedal([p]);
	assert.equal(formatParam(d, p, [0]), '1.0');
	assert.equal(formatParam(d, p, [4]), '4.6');
	assert.equal(formatParam(d, p, [10]), '10.0');
});

test('byChoice follows the selected option', () => {
	const mode = param(1, 'mode', 'choice', 0, 2, null, ['3 s', '300 ms', 'Loop']);
	const delay = param(0, 'delay', '', 0, 1, {
		kind: 'byChoice',
		choice: 'mode',
		scales: [
			{ kind: 'power', lo: 1.8, hi: 3150, curve: 2.2, unit: 'ms' },
			{ kind: 'power', lo: 0.2, hi: 350, curve: 2.2, unit: 'ms' },
			{ kind: 'exp', lo: 0.5, hi: 2, unit: 'x' },
		],
	});
	const d = pedal([delay, mode]);
	assert.equal(formatParam(d, delay, [1, 0]), '3.15 s');
	assert.equal(formatParam(d, delay, [1, 1]), '350 ms');
	assert.equal(formatParam(d, delay, [0.5, 2]), '1.00×');
	assert.equal(formatParam(d, mode, [0, 2]), 'Loop');
});

test('detents snap unless the glide switch is on', () => {
	const clock = param(0, 'clock', '', 0, 1, { kind: 'detents', values: [2000, 64000], unit: 'Hz', glide: 'smooth' });
	const smooth = param(1, 'smooth', 'switch');
	const d = pedal([clock, smooth]);
	assert.equal(formatParam(d, clock, [0.4, 0]), '2 kHz');
	assert.equal(formatParam(d, clock, [0.5, 1]), '11.3 kHz');
	assert.equal(formatParam(d, smooth, [0.5, 1]), 'On');
});
