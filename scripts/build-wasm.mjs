// SPDX-License-Identifier: GPL-3.0-or-later
// Build the npl-wasm crate and copy it into the web app.
// Cross-platform (Windows, macOS, Linux): `pnpm build:wasm`.

import { spawnSync } from 'node:child_process';
import { copyFileSync, mkdirSync, statSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const target = 'wasm32-unknown-unknown';
const built = join(root, 'target', target, 'release', 'npl_wasm.wasm');
const dest = join(root, 'web', 'app', 'static', 'npl.wasm');

/** Fail the build if the engine grows past this size (bytes). */
const SIZE_BUDGET = 512 * 1024;

const result = spawnSync('cargo', ['build', '-p', 'npl-wasm', '--target', target, '--release'], {
	cwd: root,
	stdio: 'inherit'
});
if (result.error) {
	console.error(`Could not run cargo: ${result.error.message}. Is Rust installed (rustup)?`);
	process.exit(1);
}
if (result.status !== 0) process.exit(result.status ?? 1);

mkdirSync(dirname(dest), { recursive: true });
copyFileSync(built, dest);

const size = statSync(dest).size;
console.log(`npl.wasm: ${(size / 1024).toFixed(1)} KiB -> web/app/static/npl.wasm`);
if (size > SIZE_BUDGET) {
	console.error(`npl.wasm exceeds the ${SIZE_BUDGET / 1024} KiB budget.`);
	process.exit(1);
}
