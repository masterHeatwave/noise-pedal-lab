<script lang="ts">
	import type { ParamInfo, PedalInfo } from '@npl/audio';

	interface Props {
		pedal: PedalInfo;
		values: number[];
		/** Current status-light levels (0..1), in `pedal.indicators` order. */
		indicators?: number[];
		bypassed: boolean;
		onparam: (param: number, value: number) => void;
		onbypass: (bypassed: boolean) => void;
		onremove: () => void;
	}

	let { pedal, values, indicators = [], bypassed, onparam, onbypass, onremove }: Props = $props();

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
	const hasChoice = $derived(pedal.params.some((p) => p.unit === 'choice'));

	/** Options of a choice param, split into banks by a "Bank · Option" prefix. */
	function banks(p: ParamInfo): { bank: string; items: { index: number; label: string }[] }[] {
		const out: { bank: string; items: { index: number; label: string }[] }[] = [];
		p.options.forEach((option, index) => {
			const [bank, label] = option.includes(' · ') ? option.split(' · ', 2) : ['', option];
			const last = out.at(-1);
			const item = { index, label: label ?? option };
			if (last && last.bank === bank) last.items.push(item);
			else out.push({ bank: bank ?? '', items: [item] });
		});
		return out;
	}

	// ------------------------------------------------------------ momentary buttons

	let held: Record<number, boolean> = $state({});

	function press(p: ParamInfo, down: boolean) {
		if (!!held[p.index] === down) return;
		held[p.index] = down;
		onparam(p.index, down ? 1 : 0);
	}

	// ------------------------------------------------------------ presets (one per mode)

	const PRESET_HOLD_MS = 3000;
	const presetParam = $derived(pedal.presetsBy ? pedal.params.find((p) => p.id === pedal.presetsBy) : undefined);
	let presetTimer: ReturnType<typeof setTimeout> | null = null;
	let presetSaved = false;
	let presetHolding = $state(false);
	let presetNote = $state('');
	let noteTimer: ReturnType<typeof setTimeout> | null = null;

	const presetKey = (mode: number) => `npl:preset:${pedal.id}:${mode}`;
	/** Params stored in a preset: everything except the mode itself and momentary buttons. */
	const presetParams = () => pedal.params.filter((p) => p !== presetParam && p.unit !== 'momentary');

	function note(text: string) {
		presetNote = text;
		if (noteTimer) clearTimeout(noteTimer);
		noteTimer = setTimeout(() => (presetNote = ''), 2500);
	}

	function savePreset() {
		if (!presetParam) return;
		const mode = Math.round(value(presetParam));
		const data = Object.fromEntries(presetParams().map((p) => [p.id, value(p)]));
		try {
			localStorage.setItem(presetKey(mode), JSON.stringify(data));
			note(`Saved preset for ${presetParam.options[mode] ?? 'this mode'}`);
		} catch {
			note('Could not save (browser storage unavailable)');
		}
	}

	function loadPreset() {
		if (!presetParam) return;
		const mode = Math.round(value(presetParam));
		let data: Record<string, unknown> | null = null;
		try {
			const raw = localStorage.getItem(presetKey(mode));
			data = raw ? (JSON.parse(raw) as Record<string, unknown>) : null;
		} catch {
			data = null;
		}
		if (!data) {
			note('No preset saved for this mode yet: hold 3 s to save one');
			return;
		}
		for (const p of presetParams()) {
			const v = data[p.id];
			if (typeof v === 'number' && Number.isFinite(v)) onparam(p.index, Math.min(p.max, Math.max(p.min, v)));
		}
		note(`Loaded preset for ${presetParam.options[mode] ?? 'this mode'}`);
	}

	function presetDown() {
		if (presetTimer) return;
		presetSaved = false;
		presetHolding = true;
		presetTimer = setTimeout(() => {
			presetSaved = true;
			presetHolding = false;
			savePreset();
		}, PRESET_HOLD_MS);
	}

	function presetUp(cancel = false) {
		if (!presetTimer) return;
		clearTimeout(presetTimer);
		presetTimer = null;
		presetHolding = false;
		if (!presetSaved && !cancel) loadPreset();
	}

	const isActivationKey = (e: KeyboardEvent) => e.key === ' ' || e.key === 'Enter';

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

<article class="pedal" class:bypassed class:wide={grouped || hasChoice}>
	<header>
		<h2>{pedal.name}</h2>
		<button class="remove" title="Remove pedal" aria-label="Remove {pedal.name}" onclick={onremove}>×</button>
	</header>
	<p class="desc">{pedal.description}</p>

	{#if pedal.indicators.length > 0}
		<div class="lights" aria-label="Status lights">
			{#each pedal.indicators as name, i (name)}
				<span class="light">
					<span class="led" style:opacity={0.25 + 0.75 * (indicators[i] ?? 0)} class:lit={(indicators[i] ?? 0) > 0}></span>
					{name}
				</span>
			{/each}
		</div>
	{/if}

	<div class="sections">
		{#each sections as section (section.group + section.params[0]?.id)}
			<fieldset class:group={section.group !== ''}>
				{#if section.group}<legend>{section.group}</legend>{/if}
				{#each section.params as p (p.id)}
					{#if p.unit === 'choice'}
						<div class="choice" role="radiogroup" aria-label={p.name}>
							{#each banks(p) as bank (bank.bank + bank.items[0]?.index)}
								<div class="bank">
									{#if bank.bank}<span class="bank-name">{bank.bank}</span>{/if}
									{#each bank.items as item (item.index)}
										<label class="option">
											<input
												type="radio"
												name="{pedal.id}-{p.id}"
												checked={Math.round(value(p)) === item.index}
												onchange={() => onparam(p.index, item.index)}
											/>
											<span class="led" aria-hidden="true"></span>
											{item.label}
										</label>
									{/each}
								</div>
							{/each}
						</div>
					{:else if p.unit === 'momentary'}
						<button
							class="momentary"
							class:held={held[p.index]}
							onpointerdown={(e) => {
								e.currentTarget.setPointerCapture(e.pointerId);
								press(p, true);
							}}
							onpointerup={() => press(p, false)}
							onpointercancel={() => press(p, false)}
							onlostpointercapture={() => press(p, false)}
							onkeydown={(e) => {
								if (isActivationKey(e) && !e.repeat) {
									e.preventDefault();
									press(p, true);
								}
							}}
							onkeyup={(e) => isActivationKey(e) && press(p, false)}
							onblur={() => press(p, false)}
						>
							{p.name}
						</button>
					{:else if p.unit === 'switch'}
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

	{#if presetParam}
		<div class="preset">
			<button
				class="preset-button"
				class:holding={presetHolding}
				title="Press to load this mode's preset, hold 3 seconds to save the current settings"
				onpointerdown={(e) => {
					e.currentTarget.setPointerCapture(e.pointerId);
					presetDown();
				}}
				onpointerup={() => presetUp()}
				onpointercancel={() => presetUp(true)}
				onkeydown={(e) => {
					if (isActivationKey(e) && !e.repeat) {
						e.preventDefault();
						presetDown();
					}
				}}
				onkeyup={(e) => isActivationKey(e) && presetUp()}
				onblur={() => presetUp(true)}
			>
				Preset
			</button>
			<span class="preset-note" aria-live="polite">{presetNote || 'Press: load · Hold 3 s: save'}</span>
		</div>
	{/if}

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
	.lights {
		display: flex;
		gap: 14px;
		font-size: 0.75rem;
		font-weight: 700;
		text-transform: uppercase;
		letter-spacing: 0.06em;
		color: var(--muted);
	}
	.light {
		display: flex;
		align-items: center;
		gap: 6px;
	}
	.light .led.lit {
		background: var(--accent);
		box-shadow: 0 0 8px var(--accent);
	}
	.choice {
		display: flex;
		flex-wrap: wrap;
		gap: 10px 18px;
	}
	.bank {
		display: flex;
		flex-direction: column;
		gap: 4px;
		min-width: 140px;
	}
	.bank-name {
		font-size: 0.7rem;
		font-weight: 700;
		text-transform: uppercase;
		letter-spacing: 0.08em;
		color: var(--muted);
	}
	.option {
		display: flex;
		align-items: center;
		gap: 8px;
		font-size: 0.85rem;
		cursor: pointer;
	}
	.option input {
		position: absolute;
		opacity: 0;
		pointer-events: none;
	}
	.option:focus-within {
		outline: 2px solid var(--accent);
		outline-offset: 2px;
		border-radius: 4px;
	}
	.option input:checked + .led {
		background: var(--accent);
		box-shadow: 0 0 8px var(--accent);
	}
	.momentary,
	.preset-button {
		padding: 10px 14px;
		border-radius: 999px;
		border: 2px solid var(--panel-2);
		background: var(--bg);
		color: var(--text);
		font-weight: 600;
		cursor: pointer;
		touch-action: none;
		user-select: none;
	}
	.momentary.held,
	.preset-button.holding {
		border-color: var(--accent);
		background: var(--panel-2);
	}
	.preset {
		display: flex;
		align-items: center;
		gap: 10px;
		flex-wrap: wrap;
	}
	.preset-note {
		color: var(--muted);
		font-size: 0.75rem;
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
