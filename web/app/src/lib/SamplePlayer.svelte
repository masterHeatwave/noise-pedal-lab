<script lang="ts">
	import type { Pedalboard, SampleInfo } from '@npl/audio';
	import { onDestroy, untrack } from 'svelte';
	import { DEMO, demoUrl } from '#lib/demo.ts';

	interface Props {
		board: Pedalboard;
		onerror: (message: string) => void;
	}

	let { board, onerror }: Props = $props();

	let sample: SampleInfo | null = $state(null);
	let playing = $state(false);
	let loop = $state(true);
	let position = $state(0);
	let loading = $state(false);
	let dragging = $state(false);
	let fileInput: HTMLInputElement | undefined = $state();
	let raf = 0;

	// (Re)attach to whichever board we're given; start with the demo track.
	$effect(() => {
		const current = board.currentSample;
		sample = current;
		if (!current) untrack(() => loadDemo());
		return board.onSampleEnded(() => {
			playing = false;
			position = 0;
			cancelAnimationFrame(raf);
		});
	});

	onDestroy(() => cancelAnimationFrame(raf));

	function tick() {
		position = board.position();
		raf = requestAnimationFrame(tick);
	}

	function formatTime(s: number): string {
		const m = Math.floor(s / 60);
		const sec = Math.floor(s % 60);
		return `${m}:${sec.toString().padStart(2, '0')}`;
	}

	async function loadFile(file: File | undefined) {
		if (!file) return;
		loading = true;
		stop();
		try {
			sample = await board.loadSample(file);
		} catch (err) {
			sample = board.currentSample;
			onerror(err instanceof Error ? err.message : String(err));
		} finally {
			loading = false;
		}
	}

	async function loadDemo() {
		loading = true;
		stop();
		try {
			sample = await board.loadSampleUrl(demoUrl(), DEMO.name);
		} catch (err) {
			sample = board.currentSample;
			onerror(err instanceof Error ? err.message : String(err));
		} finally {
			loading = false;
		}
	}

	function togglePlay() {
		if (!sample) return;
		if (playing) {
			board.pause();
			playing = false;
			cancelAnimationFrame(raf);
		} else {
			board.play();
			playing = true;
			tick();
		}
	}

	function stop() {
		board.stop();
		playing = false;
		position = 0;
		cancelAnimationFrame(raf);
	}

	function seek(e: Event) {
		const value = Number((e.currentTarget as HTMLInputElement).value);
		board.seek(value);
		position = value;
	}

	function onDrop(e: DragEvent) {
		e.preventDefault();
		dragging = false;
		loadFile(e.dataTransfer?.files[0]);
	}
</script>

<div class="player">
	<div
		class="drop"
		class:dragging
		role="region"
		aria-label="Load an audio sample"
		ondragover={(e) => {
			e.preventDefault();
			dragging = true;
		}}
		ondragleave={() => (dragging = false)}
		ondrop={onDrop}
	>
		<p>
			Drop an audio file here, or
			<button class="link" onclick={() => fileInput?.click()} disabled={loading}>choose a file</button>
			· or play the <button class="link" onclick={loadDemo} disabled={loading}>demo track</button>
		</p>
		<p class="small">WAV, MP3, OGG or FLAC, up to 100 MB. Your file stays on your computer; nothing is uploaded.</p>
		<input
			bind:this={fileInput}
			type="file"
			accept="audio/*,.wav,.mp3,.ogg,.flac,.m4a,.aac"
			hidden
			onchange={(e) => {
				loadFile(e.currentTarget.files?.[0]);
				e.currentTarget.value = '';
			}}
		/>
	</div>

	{#if loading}
		<p class="small">Decoding…</p>
	{:else if sample}
		<div class="transport">
			<button class="play" onclick={togglePlay} aria-label={playing ? 'Pause' : 'Play'}>
				{playing ? '❚❚' : '▶'}
			</button>
			<button onclick={stop} aria-label="Stop">■</button>
			<div class="track">
				<span class="name" title={sample.name}>{sample.name}</span>
				<input
					type="range"
					min="0"
					max={sample.duration}
					step="0.01"
					value={position}
					oninput={seek}
					aria-label="Position"
				/>
				<span class="small time">{formatTime(position)} / {formatTime(sample.duration)}</span>
			</div>
			<label class="loop">
				<input type="checkbox" bind:checked={loop} onchange={() => board.setLoop(loop)} />
				Loop
			</label>
		</div>
		{#if sample.name === DEMO.name}
			<p class="small credit">
				Demo track: “<a href={DEMO.source} target="_blank" rel="noopener">{DEMO.title}</a>” by {DEMO.author}, licensed
				<a href={DEMO.licenseUrl} target="_blank" rel="noopener">{DEMO.license}</a>.
			</p>
		{/if}
	{/if}
</div>

<style>
	.player {
		display: grid;
		gap: 12px;
	}
	.drop {
		border: 2px dashed var(--panel-2);
		border-radius: 12px;
		padding: 16px;
		text-align: center;
		transition: border-color 0.15s;
	}
	.drop.dragging {
		border-color: var(--accent);
	}
	.drop p {
		margin: 4px 0;
	}
	.small {
		color: var(--muted);
		font-size: 0.8rem;
	}
	.link {
		background: none;
		border: none;
		padding: 0;
		color: var(--accent);
		font: inherit;
		text-decoration: underline;
		cursor: pointer;
	}
	.transport {
		display: flex;
		align-items: center;
		gap: 10px;
		flex-wrap: wrap;
	}
	.transport button {
		background: var(--panel-2);
		color: var(--text);
		border: none;
		border-radius: 8px;
		width: 40px;
		height: 36px;
		font: inherit;
		cursor: pointer;
	}
	.transport .play {
		background: var(--accent);
		color: #fff;
	}
	.track {
		flex: 1;
		min-width: 200px;
		display: grid;
		grid-template-columns: 1fr auto;
		gap: 2px 10px;
		align-items: center;
	}
	.track .name {
		grid-column: span 2;
		font-size: 0.85rem;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.track input {
		accent-color: var(--accent);
	}
	.time {
		font-variant-numeric: tabular-nums;
	}
	.credit {
		margin: 0;
	}
	.credit a {
		color: var(--muted);
	}
	.loop {
		font-size: 0.85rem;
		display: flex;
		align-items: center;
		gap: 4px;
	}
</style>
