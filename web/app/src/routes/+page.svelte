<script lang="ts">
	import { Pedalboard, listInputDevices, type LatencyInfo, type Meter, type PedalInfo } from '@npl/audio';
	import PedalCard from '#lib/PedalCard.svelte';

	interface BoardPedal {
		key: number;
		info: PedalInfo;
		values: number[];
		bypassed: boolean;
	}

	let board: Pedalboard | null = $state(null);
	let status: 'idle' | 'starting' | 'running' | 'error' = $state('idle');
	let errorMessage = $state('');
	let devices: MediaDeviceInfo[] = $state([]);
	let deviceId = $state('');
	let pedals: BoardPedal[] = $state([]);
	let meter: Meter = $state({ inputPeak: 0, outputPeak: 0 });
	let latency: LatencyInfo | null = $state(null);
	let addIndex = $state(0);
	let nextKey = 0;

	const toDb = (x: number) => (x > 0 ? Math.max(-60, 20 * Math.log10(x)) : -60);
	const meterWidth = (x: number) => `${((toDb(x) + 60) / 60) * 100}%`;

	async function start() {
		status = 'starting';
		errorMessage = '';
		try {
			const b = await Pedalboard.start({ wasmUrl: new URL('npl.wasm', document.baseURI).href, deviceId: deviceId || undefined });
			b.onMeter((m) => (meter = m));
			b.onError((msg) => (errorMessage = msg));
			board = b;
			latency = b.latency();
			devices = await listInputDevices();
			status = 'running';
			// Start with a fuzz on the board.
			const fuzz = b.catalog.find((p) => p.id === 'proto-fuzz');
			if (fuzz) await add(fuzz.index);
		} catch (err) {
			status = 'error';
			errorMessage = err instanceof Error ? err.message : String(err);
		}
	}

	async function stop() {
		await board?.stop();
		board = null;
		pedals = [];
		status = 'idle';
	}

	async function restartWithDevice() {
		if (!board) return;
		await stop();
		await start();
	}

	async function add(index: number) {
		if (!board) return;
		const info = board.catalog[index];
		if (!info) return;
		await board.addPedal(index);
		pedals.push({ key: nextKey++, info, values: info.params.map((p) => p.default), bypassed: false });
	}

	async function remove(slot: number) {
		if (!board) return;
		await board.removePedal(slot);
		pedals.splice(slot, 1);
	}

	function setParam(slot: number, param: number, value: number) {
		const p = pedals[slot];
		if (!p) return;
		p.values[param] = value;
		board?.setParam(slot, param, value);
	}

	function setBypass(slot: number, bypassed: boolean) {
		const p = pedals[slot];
		if (!p) return;
		p.bypassed = bypassed;
		board?.setBypass(slot, bypassed);
	}
</script>

<main>
	<header class="top">
		<div>
			<h1>Noise Pedal Lab</h1>
			<p class="tag">Open-source noise pedals in your browser. Plug in, turn up, make noise.</p>
		</div>

		{#if status !== 'running'}
			<button class="primary" onclick={start} disabled={status === 'starting'}>
				{status === 'starting' ? 'Starting…' : 'Start audio'}
			</button>
		{:else}
			<button class="primary" onclick={stop}>Stop</button>
		{/if}
	</header>

	{#if errorMessage}
		<p class="error" role="alert">{errorMessage}</p>
	{/if}

	{#if status === 'idle' || status === 'error'}
		<section class="hint">
			<p>
				Connect your guitar to your audio interface, use headphones (to avoid feedback), then press <strong
					>Start audio</strong
				> and allow microphone access.
			</p>
		</section>
	{/if}

	{#if board}
		<section class="io">
			<label>
				Input
				<select bind:value={deviceId} onchange={restartWithDevice}>
					<option value="">Default device</option>
					{#each devices as d (d.deviceId)}
						<option value={d.deviceId}>{d.label || 'Audio input'}</option>
					{/each}
				</select>
			</label>

			<div class="meters" aria-label="Signal levels">
				<div class="meter"><span>In</span><div class="bar"><div style:width={meterWidth(meter.inputPeak)}></div></div></div>
				<div class="meter"><span>Out</span><div class="bar"><div style:width={meterWidth(meter.outputPeak)}></div></div></div>
			</div>

			{#if latency}
				<p class="latency">
					{(latency.sampleRate / 1000).toFixed(1)} kHz · browser latency ≈ {((latency.baseLatency + latency.outputLatency) * 1000).toFixed(1)} ms
					(plus your interface)
				</p>
			{/if}
		</section>

		<section class="board">
			{#each pedals as p, slot (p.key)}
				<PedalCard
					pedal={p.info}
					values={p.values}
					bypassed={p.bypassed}
					onparam={(param, value) => setParam(slot, param, value)}
					onbypass={(b) => setBypass(slot, b)}
					onremove={() => remove(slot)}
				/>
			{/each}

			<div class="add">
				<select bind:value={addIndex} aria-label="Pedal to add">
					{#each board.catalog as c (c.id)}
						<option value={c.index}>{c.name}</option>
					{/each}
				</select>
				<button onclick={() => add(addIndex)}>Add pedal</button>
			</div>
		</section>
	{/if}
</main>

<style>
	main {
		max-width: 1100px;
		margin: 0 auto;
		padding: 24px 16px 64px;
	}
	.top {
		display: flex;
		justify-content: space-between;
		align-items: center;
		gap: 16px;
		flex-wrap: wrap;
	}
	h1 {
		margin: 0;
		font-size: 1.8rem;
	}
	.tag,
	.latency,
	.hint {
		color: var(--muted);
	}
	.tag {
		margin: 4px 0 0;
	}
	button {
		font: inherit;
		cursor: pointer;
	}
	.primary {
		background: var(--accent);
		color: #fff;
		border: none;
		border-radius: 8px;
		padding: 10px 20px;
		font-weight: 600;
	}
	.primary:disabled {
		opacity: 0.6;
	}
	.error {
		color: #ff8a7a;
		background: #3a1d1a;
		padding: 10px 14px;
		border-radius: 8px;
	}
	.io {
		margin: 24px 0;
		display: flex;
		flex-wrap: wrap;
		gap: 16px 32px;
		align-items: center;
	}
	select {
		font: inherit;
		background: var(--panel);
		color: var(--text);
		border: 1px solid var(--panel-2);
		border-radius: 6px;
		padding: 6px 8px;
		margin-left: 6px;
		max-width: 260px;
	}
	.meters {
		display: grid;
		gap: 6px;
		min-width: 220px;
	}
	.meter {
		display: grid;
		grid-template-columns: 32px 1fr;
		align-items: center;
		font-size: 0.8rem;
	}
	.bar {
		height: 8px;
		background: var(--panel-2);
		border-radius: 4px;
		overflow: hidden;
	}
	.bar > div {
		height: 100%;
		background: linear-gradient(90deg, var(--ok) 70%, #e0c34a 88%, var(--accent));
	}
	.latency {
		margin: 0;
		font-size: 0.85rem;
	}
	.board {
		display: flex;
		flex-wrap: wrap;
		gap: 16px;
		align-items: flex-start;
	}
	.add {
		display: flex;
		flex-direction: column;
		gap: 8px;
		padding: 16px;
		border: 2px dashed var(--panel-2);
		border-radius: 14px;
		width: 200px;
	}
	.add button {
		background: var(--panel-2);
		color: var(--text);
		border: none;
		border-radius: 8px;
		padding: 8px;
	}
</style>
