<script lang="ts">
	import type { ParamInfo, PedalInfo } from '@npl/audio';

	interface Props {
		pedal: PedalInfo;
		values: number[];
		bypassed: boolean;
		onparam: (param: number, value: number) => void;
		onbypass: (bypassed: boolean) => void;
		onremove: () => void;
	}

	let { pedal, values, bypassed, onparam, onbypass, onremove }: Props = $props();

	/** Parameters split into consecutive sections by their `group` label. */
	const sections = $derived.by(() => {
		const out: { group: string; params: ParamInfo[] }[] = [];
		for (const p of pedal.params) {
			const last = out.at(-1);
			if (last && last.group === p.group) last.params.push(p);
			else out.push({ group: p.group, params: [p] });
		}
		return out;
	});
	const grouped = $derived(sections.some((s) => s.group !== ''));

	const value = (p: ParamInfo) => values[p.index] ?? p.default;

	function format(v: number, unit: string): string {
		switch (unit) {
			case '':
				return v.toFixed(2);
			case 'ms':
				return `${Math.round(v)} ms`;
			case 's':
				return `${v.toFixed(1)} s`;
			case 'st':
				return `${v.toFixed(1)} st`;
			case 'Hz':
				return v < 10 ? `${v.toFixed(2)} Hz` : `${v.toFixed(1)} Hz`;
			default:
				return `${v.toFixed(1)} ${unit}`;
		}
	}
</script>

<article class="pedal" class:bypassed class:wide={grouped}>
	<header>
		<h2>{pedal.name}</h2>
		<button class="remove" title="Remove pedal" aria-label="Remove {pedal.name}" onclick={onremove}>×</button>
	</header>
	<p class="desc">{pedal.description}</p>

	<div class="sections">
		{#each sections as section (section.group + section.params[0]?.id)}
			<fieldset class:group={section.group !== ''}>
				{#if section.group}<legend>{section.group}</legend>{/if}
				{#each section.params as p (p.id)}
					{#if p.unit === 'switch'}
						<label class="switch">
							<input
								type="checkbox"
								checked={value(p) >= 0.5}
								onchange={(e) => onparam(p.index, e.currentTarget.checked ? 1 : 0)}
							/>
							<span class="led" aria-hidden="true"></span>
							{p.name}
						</label>
					{:else}
						<label class="knob">
							<span class="name">{p.name}</span>
							<input
								type="range"
								min={p.min}
								max={p.max}
								step={(p.max - p.min) / 200}
								value={value(p)}
								oninput={(e) => onparam(p.index, Number(e.currentTarget.value))}
							/>
							<span class="value">{format(value(p), p.unit)}</span>
						</label>
					{/if}
				{/each}
			</fieldset>
		{/each}
	</div>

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
	.pedal.wide {
		width: min(100%, 640px);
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
	.sections {
		display: flex;
		flex-wrap: wrap;
		gap: 12px;
	}
	fieldset {
		border: none;
		margin: 0;
		padding: 0;
		display: flex;
		flex-direction: column;
		gap: 10px;
		flex: 1 1 180px;
		min-width: 0;
	}
	fieldset.group {
		border: 1px solid var(--panel-2);
		border-radius: 10px;
		padding: 10px;
	}
	legend {
		padding: 0 6px;
		font-size: 0.75rem;
		font-weight: 700;
		text-transform: uppercase;
		letter-spacing: 0.08em;
		color: var(--muted);
	}
	.knob {
		display: grid;
		grid-template-columns: 88px 1fr;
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
		min-width: 0;
	}
	.knob .value {
		color: var(--muted);
		font-size: 0.75rem;
		font-variant-numeric: tabular-nums;
	}
	.switch {
		display: flex;
		align-items: center;
		gap: 8px;
		font-size: 0.85rem;
		font-weight: 600;
		cursor: pointer;
	}
	.switch input {
		position: absolute;
		opacity: 0;
		pointer-events: none;
	}
	.switch:focus-within {
		outline: 2px solid var(--accent);
		outline-offset: 2px;
		border-radius: 4px;
	}
	.led {
		width: 10px;
		height: 10px;
		border-radius: 50%;
		background: #444;
		flex: none;
	}
	.switch input:checked + .led,
	.footswitch[aria-pressed='true'] .led {
		background: var(--accent);
		box-shadow: 0 0 8px var(--accent);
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
	.remove {
		background: none;
		border: none;
		color: var(--muted);
		font-size: 1.3rem;
		cursor: pointer;
		line-height: 1;
	}
</style>
