// The built-in demo track, used when there is no live input.
// Third-party audio: keep this credit visible wherever the track is offered
// (CC BY 4.0 requires attribution). See CREDITS.md.

export const DEMO = {
	/** Path under web/app/static/. */
	file: 'demo/post-punk.mp3',
	name: 'Post-punk (demo)',
	title: 'Post-punk',
	author: 'ValentinSosnitskiy',
	source: 'https://freesound.org/s/218209/',
	license: 'CC BY 4.0',
	licenseUrl: 'https://creativecommons.org/licenses/by/4.0/'
} as const;

export const demoUrl = () => new URL(DEMO.file, document.baseURI).href;
