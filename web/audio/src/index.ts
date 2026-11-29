// SPDX-License-Identifier: GPL-3.0-or-later
// Public API of the audio layer. Framework-free: the Svelte app (or any other
// UI) talks to audio only through this module.
//
// Signal flow:
//   [live input | sample player] -> AudioWorklet (npl.wasm engine, stereo) -> speakers
//
// The engine runs without any input connected, so the app works on machines
// with no audio interface or microphone: load a sample (or the demo track) instead.

import workletUrl from './worklet.ts?worker&url';
import { PROCESSOR_NAME, type FromWorklet, type NplExports, type ToWorklet } from './protocol.ts';
import type { ValueDisplay } from './display.ts';

export { detentValue, formatParam, formatUnit, scaleAt, type Scale, type ValueDisplay } from './display.ts';

export interface ParamInfo {
	index: number;
	id: string;
	name: string;
	min: number;
	max: number;
	default: number;
	/**
	 * '', 'dB', 'Hz', '%', 'ms', 's', 'st' (semitones), 'x' (ratio), 'switch' (0 = off, 1 = on),
	 * 'choice' (value = index into `options`) or 'momentary' (1 while held, 0 when released).
	 */
	unit: string;
	/** Section label for multi-part pedals (e.g. "Delay"); '' if none. */
	group: string;
	/** Option labels for 'choice' parameters; empty otherwise. */
	options: string[];
	/** How to print the value (see `formatParam`); null = format by `unit`. */
	display: ValueDisplay;
}

export interface PedalInfo {
	index: number;
	id: string;
	name: string;
	description: string;
	params: ParamInfo[];
	/** Names of the pedal's status lights (e.g. "Beat", "Loop"); usually empty. */
	indicators: string[];
	/** Id of a 'choice' param to keep one stored preset per option for, or null. */
	presetsBy: string | null;
}

export interface StartOptions {
	/** URL of the compiled `npl.wasm`. */
	wasmUrl: string;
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
	/** Status lights per slot, each 0 (off) .. 1 (fully lit). */
	indicators: number[][];
}

export interface SampleInfo {
	name: string;
	/** Seconds. */
	duration: number;
	sampleRate: number;
	channels: number;
}

/** What currently feeds the pedalboard. */
export type InputKind = 'none' | 'live' | 'sample';

/** Largest audio file accepted by `loadSample` (bytes). */
export const MAX_SAMPLE_BYTES = 100 * 1024 * 1024;
/** Longest audio accepted by `loadSample` (seconds). */
export const MAX_SAMPLE_SECONDS = 10 * 60;

/** Compile the engine and read its pedal catalog (no audio needed). */
export async function loadEngine(wasmUrl: string): Promise<{ module: WebAssembly.Module; catalog: PedalInfo[] }> {
	const response = await fetch(wasmUrl);
	if (!response.ok) throw new Error(`Could not load ${wasmUrl}: ${response.status}. Did you run "pnpm build:wasm"?`);
	const module = await WebAssembly.compile(await response.arrayBuffer());
	const instance = await WebAssembly.instantiate(module, {});
	const ex = instance.exports as unknown as NplExports;
	// Call into wasm *before* touching memory.buffer: building the catalog
	// allocates, which can grow (and so detach) the memory's ArrayBuffer.
	const ptr = ex.npl_catalog_ptr();
	const len = ex.npl_catalog_len();
	const bytes = new Uint8Array(ex.memory.buffer, ptr, len);
	const catalog = JSON.parse(new TextDecoder().decode(bytes)) as PedalInfo[];
	return { module, catalog };
}

/** Audio inputs, with labels once microphone permission has been granted. */
export async function listInputDevices(): Promise<MediaDeviceInfo[]> {
	if (!navigator.mediaDevices?.enumerateDevices) return [];
	const devices = await navigator.mediaDevices.enumerateDevices();
	return devices.filter((d) => d.kind === 'audioinput');
}

/** A running pedalboard: an input source -> engine -> speakers. */
export class Pedalboard {
	readonly catalog: PedalInfo[];
	private nextId = 1;
	private pending = new Map<number, (reply: Extract<FromWorklet, { type: 'reply' }>) => void>();
	private meterListeners = new Set<(m: Meter) => void>();
	private errorListeners = new Set<(message: string) => void>();
	private sampleEndListeners = new Set<() => void>();

	// Live input
	private stream: MediaStream | null = null;
	private liveSource: MediaStreamAudioSourceNode | null = null;

	// Sample player
	private sample: AudioBuffer | null = null;
	private sampleInfo: SampleInfo | null = null;
	private player: AudioBufferSourceNode | null = null;
	private playStartedAt = 0; // ctx.currentTime when playback (re)started
	private playOffset = 0; // seconds into the sample at that moment
	private looping = true;

	private constructor(
		private readonly ctx: AudioContext,
		private readonly node: AudioWorkletNode,
		catalog: PedalInfo[]
	) {
		this.catalog = catalog;
	}

	/**
	 * Start the engine with no input connected. Must be called from a user
	 * gesture (e.g. a button click) so the browser allows audio to start.
	 */
	static async start(opts: StartOptions): Promise<Pedalboard> {
		const { module, catalog } = await loadEngine(opts.wasmUrl);
		const ctx = new AudioContext({ latencyHint: 'interactive' });
		try {
			await ctx.audioWorklet.addModule(workletUrl);
			const node = new AudioWorkletNode(ctx, PROCESSOR_NAME, {
				numberOfInputs: 1,
				numberOfOutputs: 1,
				outputChannelCount: [2],
				// Stereo in: mono sources are up-mixed to two identical channels.
				channelCount: 2,
				channelCountMode: 'explicit',
				channelInterpretation: 'speakers'
			});
			const board = new Pedalboard(ctx, node, catalog);
			await board.load(module);
			node.connect(ctx.destination);
			await ctx.resume();
			return board;
		} catch (err) {
			await ctx.close();
			throw err;
		}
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

	// ---------------------------------------------------------------- pedals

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

	// ---------------------------------------------------------------- inputs

	/** What currently feeds the engine. */
	get input(): InputKind {
		if (this.liveSource) return 'live';
		if (this.sample) return 'sample';
		return 'none';
	}

	/**
	 * Use a live input (audio interface or microphone). Stops the sample player.
	 * Throws a readable error if there is no input device or permission is denied.
	 */
	async useLiveInput(deviceId?: string): Promise<void> {
		if (!navigator.mediaDevices?.getUserMedia) {
			throw new Error('This browser does not support audio input. Load a sample instead.');
		}
		let stream: MediaStream;
		try {
			// Turn off all voice processing: it would destroy a guitar signal.
			stream = await navigator.mediaDevices.getUserMedia({
				audio: {
					deviceId: deviceId ? { exact: deviceId } : undefined,
					echoCancellation: false,
					noiseSuppression: false,
					autoGainControl: false,
					channelCount: { ideal: 1 }
				}
			});
		} catch (err) {
			const name = err instanceof DOMException ? err.name : '';
			if (name === 'NotFoundError' || name === 'OverconstrainedError') {
				throw new Error('No audio input found. Connect an audio interface or microphone, or load a sample instead.');
			}
			if (name === 'NotAllowedError' || name === 'SecurityError') {
				throw new Error('Microphone access was blocked. Allow it in the browser address bar, or load a sample instead.');
			}
			throw err;
		}
		this.disconnectInput();
		this.stream = stream;
		this.liveSource = this.ctx.createMediaStreamSource(stream);
		this.liveSource.connect(this.node);
	}

	/**
	 * Decode an audio file (WAV, MP3, OGG, FLAC, AAC... whatever the browser
	 * supports) as the input sample. Nothing is uploaded: the file stays in
	 * the browser. Disconnects any live input. Does not start playback.
	 */
	async loadSample(file: Blob, name = file instanceof File ? file.name : 'sample'): Promise<SampleInfo> {
		if (file.size > MAX_SAMPLE_BYTES) {
			throw new Error(`That file is too large (max ${MAX_SAMPLE_BYTES / 1024 / 1024} MB).`);
		}
		let buffer: AudioBuffer;
		try {
			buffer = await this.ctx.decodeAudioData(await file.arrayBuffer());
		} catch {
			throw new Error(`Could not read "${name}". Try a WAV, MP3, OGG or FLAC file.`);
		}
		if (buffer.duration > MAX_SAMPLE_SECONDS) {
			throw new Error(`That sample is too long (max ${MAX_SAMPLE_SECONDS / 60} minutes).`);
		}
		return this.setSample(buffer, name);
	}

	/** Fetch an audio file from a URL (e.g. the built-in demo track) and load it as the sample. */
	async loadSampleUrl(url: string, name: string): Promise<SampleInfo> {
		const response = await fetch(url);
		if (!response.ok) throw new Error(`Could not load ${name} (${response.status}).`);
		return this.loadSample(await response.blob(), name);
	}

	private setSample(buffer: AudioBuffer, name: string): SampleInfo {
		this.disconnectInput();
		this.sample = buffer;
		this.playOffset = 0;
		this.sampleInfo = { name, duration: buffer.duration, sampleRate: buffer.sampleRate, channels: buffer.numberOfChannels };
		return this.sampleInfo;
	}

	/** The loaded sample, if any. */
	get currentSample(): SampleInfo | null {
		return this.sampleInfo;
	}

	get isPlaying(): boolean {
		return this.player !== null;
	}

	/** Loop the sample (default on). Takes effect immediately. */
	setLoop(loop: boolean) {
		this.looping = loop;
		if (this.player) this.player.loop = loop;
	}

	/** Start or resume the loaded sample. */
	play() {
		if (!this.sample || this.player) return;
		const player = this.ctx.createBufferSource();
		player.buffer = this.sample;
		player.loop = this.looping;
		player.connect(this.node);
		player.onended = () => {
			if (this.player !== player) return; // stopped by pause()/stop()
			this.player = null;
			this.playOffset = 0;
			for (const l of this.sampleEndListeners) l();
		};
		if (this.playOffset >= this.sample.duration) this.playOffset = 0;
		player.start(0, this.playOffset);
		this.playStartedAt = this.ctx.currentTime;
		this.player = player;
	}

	/** Pause, keeping the position. */
	pause() {
		if (!this.player) return;
		this.playOffset = this.position();
		this.stopPlayer();
	}

	/** Stop and rewind to the start. */
	stop() {
		this.stopPlayer();
		this.playOffset = 0;
	}

	/** Jump to `seconds` into the sample. */
	seek(seconds: number) {
		if (!this.sample) return;
		const wasPlaying = this.isPlaying;
		this.stopPlayer();
		this.playOffset = Math.min(Math.max(0, seconds), this.sample.duration);
		if (wasPlaying) this.play();
	}

	/** Current playback position in seconds. */
	position(): number {
		if (!this.sample) return 0;
		if (!this.player) return this.playOffset;
		const t = this.playOffset + (this.ctx.currentTime - this.playStartedAt);
		const d = this.sample.duration;
		return this.player.loop ? t % d : Math.min(t, d);
	}

	private stopPlayer() {
		const p = this.player;
		this.player = null;
		if (p) {
			p.onended = null;
			p.stop();
			p.disconnect();
		}
	}

	/** Disconnect whatever feeds the engine (live input or sample). */
	disconnectInput() {
		this.stopPlayer();
		this.sample = null;
		this.sampleInfo = null;
		this.playOffset = 0;
		if (this.liveSource) {
			this.liveSource.disconnect();
			this.liveSource = null;
		}
		if (this.stream) {
			for (const track of this.stream.getTracks()) track.stop();
			this.stream = null;
		}
	}

	// ---------------------------------------------------------------- events & info

	onMeter(listener: (m: Meter) => void): () => void {
		this.meterListeners.add(listener);
		return () => this.meterListeners.delete(listener);
	}

	onError(listener: (message: string) => void): () => void {
		this.errorListeners.add(listener);
		return () => this.errorListeners.delete(listener);
	}

	/** Called when a non-looping sample reaches its end. */
	onSampleEnded(listener: () => void): () => void {
		this.sampleEndListeners.add(listener);
		return () => this.sampleEndListeners.delete(listener);
	}

	latency(): LatencyInfo {
		return {
			sampleRate: this.ctx.sampleRate,
			baseLatency: this.ctx.baseLatency ?? 0,
			outputLatency: this.ctx.outputLatency ?? 0
		};
	}

	/** Disconnect everything and close the audio context. */
	async shutdown(): Promise<void> {
		this.disconnectInput();
		this.node.disconnect();
		await this.ctx.close();
	}
}
