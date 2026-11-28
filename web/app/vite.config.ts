import adapter from '@sveltejs/adapter-static';
import { sveltekit } from '@sveltejs/kit/vite';
import { defineConfig } from 'vite';

// Node's process global (avoids adding @types/node just for this file).
declare const process: { env: Record<string, string | undefined> };

// Cross-origin isolation enables SharedArrayBuffer (used later for lock-free
// parameter passing to the audio thread). Production hosting sets the same
// headers via static/_headers.
const isolationHeaders = {
	'Cross-Origin-Opener-Policy': 'same-origin',
	'Cross-Origin-Embedder-Policy': 'require-corp'
};

export default defineConfig({
	plugins: [
		sveltekit({
			compilerOptions: {
				// Force runes mode for the project, except for libraries. Can be removed in svelte 6.
				runes: ({ filename }) =>
					filename.split(/[/\\]/).includes('node_modules') ? undefined : true
			},
			// Fully static site: the app runs entirely in the browser.
			adapter: adapter({ fallback: '404.html' }),
			// Sub-path hosting, e.g. GitHub Pages serves the app at /noise-pedal-lab.
			// Set BASE_PATH at build time; empty (site root) otherwise.
			paths: { base: (process.env.BASE_PATH ?? '') as '' | `/${string}` }
		})
	],
	server: {
		// In GitHub Codespaces, listen on all interfaces so the port forwarder
		// can always reach the dev server (locally it stays on localhost only).
		host: process.env.CODESPACES ? '0.0.0.0' : undefined,
		headers: isolationHeaders,
		// Allow GitHub Codespaces' forwarded addresses (*.app.github.dev).
		allowedHosts: ['.app.github.dev']
	},
	preview: { headers: isolationHeaders }
});
