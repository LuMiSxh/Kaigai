const KEY = 'kaigai.prefs';

export type Mode = 'subtitles' | 'watch';

interface Stored {
	mode: Mode;
	fontScale: number;
	keepAwake: boolean;
	showPartials: boolean;
	/** Extra subtitle offset for VODs, in milliseconds (positive = later). */
	vodOffsetMs: number;
}

const DEFAULTS: Stored = {
	mode: 'subtitles',
	fontScale: 1,
	keepAwake: true,
	showPartials: true,
	vodOffsetMs: 0
};

function load(): Stored {
	try {
		return { ...DEFAULTS, ...JSON.parse(localStorage.getItem(KEY) ?? '{}') };
	} catch {
		return DEFAULTS;
	}
}

/** Per-device preferences, persisted in localStorage. */
class Prefs {
	#initial = load();
	mode = $state<Mode>(this.#initial.mode);
	fontScale = $state(this.#initial.fontScale);
	keepAwake = $state(this.#initial.keepAwake);
	showPartials = $state(this.#initial.showPartials);
	vodOffsetMs = $state(this.#initial.vodOffsetMs);

	save() {
		const value: Stored = {
			mode: this.mode,
			fontScale: this.fontScale,
			keepAwake: this.keepAwake,
			showPartials: this.showPartials,
			vodOffsetMs: this.vodOffsetMs
		};
		localStorage.setItem(KEY, JSON.stringify(value));
	}
}

export const prefs = new Prefs();
