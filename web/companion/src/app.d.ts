// See https://svelte.dev/docs/kit/types#app.d.ts
declare global {
	interface Window {
		onYouTubeIframeAPIReady?: () => void;
	}
	namespace App {}
}

export {};
