// SPDX-License-Identifier: GPL-3.0-or-later
// AudioWorklet processor: runs on the browser's real-time audio thread.
//
// Rules for this file (same as the Rust audio path): no allocation in
// process() beyond what the browser itself does, no awaits, no logging.

import { PROCESSOR_NAME, type FromWorklet, type NplExports, type ToWorklet } from './protocol.ts';

// Minimal typings for the AudioWorkletGlobalScope (not in lib.dom).
declare const sampleRate: number;
declare function registerProcessor(name: string, ctor: new (options?: unknown) => AudioWorkletProcessor): void;
declare class AudioWorkletProcessor {
	readonly port: MessagePort;
	constructor(options?: unknown);
}

/** Send meter values roughly every 16 blocks (~43 ms at 48 kHz). */
const METER_EVERY_BLOCKS = 16;

class NplProcessor extends AudioWorkletProcessor {
	private ex: NplExports | null = null;
	private io: Float32Array = new Float32Array(0);
	private ioR: Float32Array = new Float32Array(0);
	private ioPtr = 0;
	private ioPtrR = 0;
	/** Number of pedals on the board (to poll their status lights). */
	private slots = 0;
	private blocks = 0;
	private inPeak = 0;
	private outPeak = 0;

	constructor(options?: unknown) {
		super(options);
		this.port.onmessage = (e: MessageEvent<ToWorklet>) => this.onMessage(e.data);
	}

	private send(msg: FromWorklet) {
		this.port.postMessage(msg);
	}

	private async onMessage(msg: ToWorklet) {
		try {
			switch (msg.type) {
				case 'load': {
					const instance = await WebAssembly.instantiate(msg.module, {});
					const ex = instance.exports as unknown as NplExports;
					if (ex.npl_init(sampleRate) !== 0) throw new Error('npl_init failed');
					this.ioPtr = ex.npl_io_ptr();
					this.ioPtrR = ex.npl_io_ptr_r();
					this.ex = ex;
					this.refreshView();
					this.send({ type: 'ready' });
					break;
				}
				case 'add': {
					const slot = this.ex?.npl_add_pedal(msg.registryIndex) ?? -1;
					if (slot >= 0) this.slots = slot + 1;
					this.send({ type: 'reply', id: msg.id, ok: slot >= 0, slot, error: slot < 0 ? 'add failed' : undefined });
					break;
				}
				case 'remove': {
					const r = this.ex?.npl_remove_pedal(msg.slot) ?? -1;
					if (r === 0) this.slots = Math.max(0, this.slots - 1);
					this.send({ type: 'reply', id: msg.id, ok: r === 0 });
					break;
				}
				case 'param':
					this.ex?.npl_set_param(msg.slot, msg.param, msg.value);
					break;
				case 'bypass':
					this.ex?.npl_set_bypass(msg.slot, msg.bypassed ? 1 : 0);
					break;
			}
		} catch (err) {
			this.send({ type: 'error', message: String(err) });
		}
	}

	/** (Re)create the Float32Array view; needed again if wasm memory grows. */
	private refreshView() {
		if (!this.ex) return;
		const maxBlock = this.ex.npl_max_block();
		this.io = new Float32Array(this.ex.memory.buffer, this.ioPtr, maxBlock);
		this.ioR = new Float32Array(this.ex.memory.buffer, this.ioPtrR, maxBlock);
	}

	/** Status lights of every pedal, by slot (empty arrays for pedals without any). */
	private readIndicators(ex: NplExports): number[][] {
		const all: number[][] = [];
		for (let slot = 0; slot < this.slots; slot++) {
			const count = ex.npl_indicator_count(slot);
			const lights: number[] = [];
			for (let i = 0; i < count; i++) lights.push(ex.npl_indicator(slot, i));
			all.push(lights);
		}
		return all;
	}

	process(inputs: Float32Array[][], outputs: Float32Array[][]): boolean {
		const out = outputs[0];
		if (!out || out.length === 0) return true;
		const ex = this.ex;
		if (!ex) return true; // not loaded yet: output stays silent

		// A grown memory detaches the old buffer (byteLength becomes 0).
		if (this.io.byteLength === 0) this.refreshView();

		const first = out[0]!;
		const n = Math.min(first.length, this.io.length);
		// Stereo in: channel 0 = left, channel 1 = right. A mono source is
		// up-mixed to identical channels, which stereo pedals treat as "mono in".
		const inL = inputs[0]?.[0];
		const inR = inputs[0]?.[1] ?? inL;

		if (inL && inR) {
			this.io.set(inL.subarray(0, n));
			this.ioR.set(inR.subarray(0, n));
			for (let i = 0; i < n; i++) {
				const a = Math.max(Math.abs(inL[i]!), Math.abs(inR[i]!));
				if (a > this.inPeak) this.inPeak = a;
			}
		} else {
			this.io.fill(0, 0, n);
			this.ioR.fill(0, 0, n);
		}

		ex.npl_process_stereo(n);
		// Processing can't grow memory, but stay safe if it ever does.
		if (this.io.byteLength === 0) this.refreshView();

		const outL = this.io.subarray(0, n);
		const outR = this.ioR.subarray(0, n);
		for (let i = 0; i < n; i++) {
			const a = Math.max(Math.abs(outL[i]!), Math.abs(outR[i]!));
			if (a > this.outPeak) this.outPeak = a;
		}
		out[0]!.set(outL);
		if (out[1]) out[1].set(outR);

		if (++this.blocks >= METER_EVERY_BLOCKS) {
			this.send({ type: 'meter', inputPeak: this.inPeak, outputPeak: this.outPeak, indicators: this.readIndicators(ex) });
			this.blocks = 0;
			this.inPeak = 0;
			this.outPeak = 0;
		}
		return true;
	}
}

registerProcessor(PROCESSOR_NAME, NplProcessor);
