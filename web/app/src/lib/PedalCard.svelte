<script lang="ts">
	import type { PedalInfo } from '@npl/audio';

	interface Props {
		pedal: PedalInfo;
		values: number[];
		bypassed: boolean;
		onparam: (param: number, value: number) => void;
		onbypass: (bypassed: boolean) => void;
		onremove: () => void;
	}

	let { pedal, values, bypassed, onparam, onbypass, onremove }: Props = $props();

	function format(value: number, unit: string): string {
		if (unit === '') return value.toFixed(2);
		return `${value.toFixed(1)} ${unit}`;
	}
</script>

<article class="pedal" class:bypassed>
	<header>
		<h2>{pedal.name}</h2>
		<button class="remove" title="Remove pedal" aria-label="Remove {pedal.name}" onclick={onremove}>×</button>
	</header>
	<p class="desc">{pedal.description}</p>

	{#each pedal.params as p (p.id)}
		<label class="knob">
			<span class="name">{p.name}</span>
			<input
				type="range"
				min={p.min}
				max={p.max}
				step={(p.max - p.min) / 200}
				value={values[p.index] ?? p.default}
				oninput={(e) => onparam(p.index, Number(e.currentTarget.value))}
			/>
			<span class="value">{format(values[p.index] ?? p.default, p.unit)}</span>
		</label>
	{/each}

	<button class="footswitch" aria-pressed={!bypassed} onclick={() => onbypass(!bypassed)}>
		<span class="led" aria-hidden="true"></span>
		{bypassed ? 'Off' : 'On'}
	</button>
</article>

<style>
	.pedal {
		background: var(--panel);
		border: 2px solid var(--panel-2);
		border-radius: 14px;
		padding: 16px;
		width: 220px;
		display: flex;
		flex-direction: column;
		gap: 10px;
		transition: opacity 0.15s;
	}
	.pedal.bypassed {
		opacity: 0.6;
	}
	header {
		display: flex;
		justify-content: space-between;
		align-items: center;
	}
	h2 {
		margin: 0;
		font-size: 1.05rem;
		letter-spacing: 0.02em;
	}
	.desc {
		margin: 0;
		color: var(--muted);
		font-size: 0.8rem;
		min-height: 2.4em;
	}
	.knob {
		display: grid;
		grid-template-columns: 52px 1fr;
		grid-template-rows: auto auto;
		column-gap: 8px;
		font-size: 0.85rem;
	}
	.knob .name {
		grid-row: span 2;
		align-self: center;
	}
	.knob input {
		accent-color: var(--accent);
	}
	.knob .value {
		color: var(--muted);
		font-size: 0.75rem;
		font-variant-numeric: tabular-nums;
	}
	.footswitch {
		margin-top: 6px;
		display: flex;
		align-items: center;
		justify-content: center;
		gap: 8px;
		padding: 10px;
		border-radius: 999px;
		border: 2px solid var(--panel-2);
		background: var(--panel-2);
		color: var(--text);
		font-weight: 600;
		cursor: pointer;
	}
	.led {
		width: 10px;
		height: 10px;
		border-radius: 50%;
		background: #444;
	}
	.footswitch[aria-pressed='true'] .led {
		background: var(--accent);
		box-shadow: 0 0 8px var(--accent);
	}
	.remove {
		background: none;
		border: none;
		color: var(--muted);
		font-size: 1.3rem;
		cursor: pointer;
		line-height: 1;
	}
</style>
