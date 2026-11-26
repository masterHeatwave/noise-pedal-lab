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
	private ioPtr = 0;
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
					this.ex = ex;
					this.refreshView();
					this.send({ type: 'ready' });
					break;
				}
				case 'add': {
					const slot = this.ex?.npl_add_pedal(msg.registryIndex) ?? -1;
					this.send({ type: 'reply', id: msg.id, ok: slot >= 0, slot, error: slot < 0 ? 'add failed' : undefined });
					break;
				}
				case 'remove': {
					const r = this.ex?.npl_remove_pedal(msg.slot) ?? -1;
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
		const input = inputs[0]?.[0];

		if (input) {
			this.io.set(input.subarray(0, n));
			for (let i = 0; i < n; i++) {
				const a = Math.abs(input[i]!);
				if (a > this.inPeak) this.inPeak = a;
			}
		} else {
			this.io.fill(0, 0, n);
		}

		ex.npl_process(n);

		const processed = this.io.subarray(0, n);
		for (let i = 0; i < n; i++) {
			const a = Math.abs(processed[i]!);
			if (a > this.outPeak) this.outPeak = a;
		}
		for (const channel of out) channel.set(processed);

		if (++this.blocks >= METER_EVERY_BLOCKS) {
			this.send({ type: 'meter', inputPeak: this.inPeak, outputPeak: this.outPeak });
			this.blocks = 0;
			this.inPeak = 0;
			this.outPeak = 0;
		}
		return true;
	}
}

registerProcessor(PROCESSOR_NAME, NplProcessor);
