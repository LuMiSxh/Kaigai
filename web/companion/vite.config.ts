import adapter from '@sveltejs/adapter-static';
import { sveltekit } from '@sveltejs/kit/vite';
import { defineConfig } from 'vite';

export default defineConfig({
	plugins: [
		sveltekit({
			adapter: adapter(),
			// The desktop app serves this build itself; relative asset URLs keep it
			// working from any path prefix, such as GitHub Pages.
			paths: { relative: true },
			// Registered manually: only secure contexts (HTTPS, e.g. GitHub Pages) can.
			serviceWorker: { register: false }
		})
	],
	server: {
		// `pnpm dev` talks to a running desktop app on the default companion port.
		proxy: { '/ws': { target: 'ws://127.0.0.1:7317', ws: true } }
	}
});
