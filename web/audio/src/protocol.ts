// SPDX-License-Identifier: GPL-3.0-or-later
// Messages exchanged between the main thread and the AudioWorklet.
// Shared by index.ts and worklet.ts so both sides stay in sync.

export type ToWorklet =
	| { type: 'load'; module: WebAssembly.Module }
	| { type: 'add'; id: number; registryIndex: number }
	| { type: 'remove'; id: number; slot: number }
	| { type: 'param'; slot: number; param: number; value: number }
	| { type: 'bypass'; slot: number; bypassed: boolean };

export type FromWorklet =
	| { type: 'ready' }
	| { type: 'reply'; id: number; ok: boolean; slot?: number; error?: string }
	| { type: 'meter'; inputPeak: number; outputPeak: number; indicators: number[][] }
	| { type: 'error'; message: string };

/** The C-style ABI exported by the `npl-wasm` crate. */
export interface NplExports {
	memory: WebAssembly.Memory;
	npl_init(sampleRate: number): number;
	npl_io_ptr(): number;
	npl_max_block(): number;
	npl_process(len: number): void;
	npl_io_ptr_r(): number;
	npl_process_stereo(len: number): void;
	npl_indicator_count(slot: number): number;
	npl_indicator(slot: number, index: number): number;
	npl_add_pedal(registryIndex: number): number;
	npl_remove_pedal(slot: number): number;
	npl_set_param(slot: number, param: number, value: number): void;
	npl_set_bypass(slot: number, bypassed: number): void;
	npl_catalog_ptr(): number;
	npl_catalog_len(): number;
}

export const PROCESSOR_NAME = 'npl-processor';
