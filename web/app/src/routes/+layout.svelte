<script lang="ts">
	import favicon from '#lib/assets/favicon.svg';
	import type { LayoutProps } from './$types';

	let { children }: LayoutProps = $props();
</script>

<svelte:head>
	<link rel="icon" href={favicon} />
	<title>Noise Pedal Lab</title>
	<meta name="description" content="Open-source noise and experimental guitar pedals in your browser." />
</svelte:head>

{@render children()}

<style>
	:global(:root) {
		--bg: #121216;
		--panel: #1d1d22;
		--panel-2: #26262d;
		--text: #ecebe8;
		--muted: #9a99a0;
		--accent: #e8553d;
		--ok: #4cc38a;
		color-scheme: dark;
	}
	:global(body) {
		margin: 0;
		background: var(--bg);
		color: var(--text);
		font-family:
			system-ui,
			-apple-system,
			'Segoe UI',
			sans-serif;
	}
</style>
