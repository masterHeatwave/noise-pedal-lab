// SPDX-License-Identifier: GPL-3.0-or-later
// Public API of the audio layer. Framework-free: the Svelte app (or any other
// UI) talks to audio only through this module.

import workletUrl from './worklet.ts?worker&url';
import { PROCESSOR_NAME, type FromWorklet, type NplExports, type ToWorklet } from './protocol.ts';

export interface ParamInfo {
	index: number;
	id: string;
	name: string;
	min: number;
	max: number;
	default: number;
	/** '', 'dB', 'Hz' or '%'. */
	unit: string;
}

export interface PedalInfo {
	index: number;
	id: string;
	name: string;
	description: string;
	params: ParamInfo[];
}

export interface StartOptions {
	/** URL of the compiled `npl.wasm`. */
	wasmUrl: string;
	/** Input device from `listInputDevices()`; default device if omitted. */
	deviceId?: string;
}

export interface LatencyInfo {
	sampleRate: number;
	/** Seconds of processing latency inside the browser's audio graph. */
	baseLatency: number;
	/** Seconds from the graph to the speakers, as reported by the browser (may be 0 if unknown). */
	outputLatency: number;
}

export interface Meter {
	inputPeak: number;
	outputPeak: number;
}

/** Compile the engine and read its pedal catalog (no audio needed). */
export async function loadEngine(wasmUrl: string): Promise<{ module: WebAssembly.Module; catalog: PedalInfo[] }> {
	const response = await fetch(wasmUrl);
	if (!response.ok) throw new Error(`Could not load ${wasmUrl}: ${response.status}. Did you run "pnpm build:wasm"?`);
	const module = await WebAssembly.compile(await response.arrayBuffer());
	const instance = await WebAssembly.instantiate(module, {});
	const ex = instance.exports as unknown as NplExports;
	const bytes = new Uint8Array(ex.memory.buffer, ex.npl_catalog_ptr(), ex.npl_catalog_len());
	const catalog = JSON.parse(new TextDecoder().decode(bytes)) as PedalInfo[];
	return { module, catalog };
}

/** Audio inputs, with labels once microphone permission has been granted. */
export async function listInputDevices(): Promise<MediaDeviceInfo[]> {
	const devices = await navigator.mediaDevices.enumerateDevices();
	return devices.filter((d) => d.kind === 'audioinput');
}

/** A running pedalboard: guitar in -> engine -> speakers. */
export class Pedalboard {
	readonly catalog: PedalInfo[];
	private nextId = 1;
	private pending = new Map<number, (reply: Extract<FromWorklet, { type: 'reply' }>) => void>();
	private meterListeners = new Set<(m: Meter) => void>();
	private errorListeners = new Set<(message: string) => void>();

	private constructor(
		private readonly ctx: AudioContext,
		private readonly stream: MediaStream,
		private readonly source: MediaStreamAudioSourceNode,
		private readonly node: AudioWorkletNode,
		catalog: PedalInfo[]
	) {
		this.catalog = catalog;
	}

	/** Must be called from a user gesture (e.g. a button click). */
	static async start(opts: StartOptions): Promise<Pedalboard> {
		const { module, catalog } = await loadEngine(opts.wasmUrl);

		const ctx = new AudioContext({ latencyHint: 'interactive' });
		await ctx.audioWorklet.addModule(workletUrl);

		// Turn off all voice processing: it would destroy a guitar signal.
		const stream = await navigator.mediaDevices.getUserMedia({
			audio: {
				deviceId: opts.deviceId ? { exact: opts.deviceId } : undefined,
				echoCancellation: false,
				noiseSuppression: false,
				autoGainControl: false,
				channelCount: { ideal: 1 }
			}
		});

		const source = ctx.createMediaStreamSource(stream);
		const node = new AudioWorkletNode(ctx, PROCESSOR_NAME, {
			numberOfInputs: 1,
			numberOfOutputs: 1,
			outputChannelCount: [2],
			channelCount: 1,
			channelCountMode: 'explicit',
			channelInterpretation: 'speakers'
		});

		const board = new Pedalboard(ctx, stream, source, node, catalog);
		await board.load(module);

		source.connect(node);
		node.connect(ctx.destination);
		await ctx.resume();
		return board;
	}

	private load(module: WebAssembly.Module): Promise<void> {
		return new Promise((resolve, reject) => {
			this.node.port.onmessage = (e: MessageEvent<FromWorklet>) => {
				const msg = e.data;
				switch (msg.type) {
					case 'ready':
						resolve();
						break;
					case 'reply':
						this.pending.get(msg.id)?.(msg);
						this.pending.delete(msg.id);
						break;
					case 'meter':
						for (const l of this.meterListeners) l(msg);
						break;
					case 'error':
						reject(new Error(msg.message));
						for (const l of this.errorListeners) l(msg.message);
						break;
				}
			};
			this.post({ type: 'load', module });
		});
	}

	private post(msg: ToWorklet) {
		this.node.port.postMessage(msg);
	}

	private request(msg: ToWorklet & { id: number }): Promise<Extract<FromWorklet, { type: 'reply' }>> {
		return new Promise((resolve) => {
			this.pending.set(msg.id, resolve);
			this.post(msg);
		});
	}

	/** Append a pedal by catalog index. Resolves to its slot index. */
	async addPedal(registryIndex: number): Promise<number> {
		const reply = await this.request({ type: 'add', id: this.nextId++, registryIndex });
		if (!reply.ok || reply.slot === undefined) throw new Error(reply.error ?? 'Could not add pedal');
		return reply.slot;
	}

	/** Remove the pedal in `slot`; later slots shift down by one. */
	async removePedal(slot: number): Promise<void> {
		const reply = await this.request({ type: 'remove', id: this.nextId++, slot });
		if (!reply.ok) throw new Error('Could not remove pedal');
	}

	setParam(slot: number, param: number, value: number) {
		this.post({ type: 'param', slot, param, value });
	}

	setBypass(slot: number, bypassed: boolean) {
		this.post({ type: 'bypass', slot, bypassed });
	}

	onMeter(listener: (m: Meter) => void): () => void {
		this.meterListeners.add(listener);
		return () => this.meterListeners.delete(listener);
	}

	onError(listener: (message: string) => void): () => void {
		this.errorListeners.add(listener);
		return () => this.errorListeners.delete(listener);
	}

	latency(): LatencyInfo {
		return {
			sampleRate: this.ctx.sampleRate,
			baseLatency: this.ctx.baseLatency ?? 0,
			outputLatency: this.ctx.outputLatency ?? 0
		};
	}

	async stop(): Promise<void> {
		this.source.disconnect();
		this.node.disconnect();
		for (const track of this.stream.getTracks()) track.stop();
		await this.ctx.close();
	}
}
