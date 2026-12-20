/** Playhead this far past the transcribed range triggers a restart there. */
const AHEAD_LIMIT_MS = 30_000;
/** Transcription restarts this far before the playhead, so the first words are not cut. */
const LEAD_MS = 2000;
/** The playhead must rest this long outside the range, so scrubbing does not spam restarts. */
const SETTLE_MS = 800;
/** Movement within this window still counts as resting. */
const STILL_MS = 1500;
/** A playhead this far from the last request's is a new seek, even before the desktop answered. */
const NEW_SEEK_MS = 5000;

export interface SeekState {
	/** Where the playhead rested outside the range, and since when. */
	resting: { tMs: number; since: number } | null;
	/** The restart asked for and not yet confirmed by the desktop. */
	requested: { fromMs: number; tMs: number } | null;
}

export const NO_SEEK: SeekState = { resting: null, requested: null };

export interface SeekPlan {
	state: SeekState;
	/** Media time to restart transcription from, when one should be requested now. */
	fromMs: number | null;
}

/**
 * Decides whether the desktop should restart transcription for a VOD playhead
 * at `tMs`, given the range `[startMs, processedMs]` it has transcribed.
 * `now` is any monotonic clock in milliseconds.
 */
export function planSeek(state: SeekState, tMs: number, startMs: number, processedMs: number, now: number): SeekPlan {
	const requested = state.requested && state.requested.fromMs === startMs ? null : state.requested;
	const reached = Math.max(processedMs, startMs);
	const outside = tMs < startMs || tMs > reached + AHEAD_LIMIT_MS;
	if (!outside) return { state: { resting: null, requested }, fromMs: null };
	if (requested && Math.abs(tMs - requested.tMs) <= NEW_SEEK_MS) return { state: { resting: null, requested }, fromMs: null };

	const resting = state.resting && Math.abs(tMs - state.resting.tMs) <= STILL_MS ? state.resting : { tMs, since: now };
	if (now - resting.since < SETTLE_MS) return { state: { resting, requested }, fromMs: null };

	const fromMs = Math.max(0, tMs - LEAD_MS);
	return { state: { resting: null, requested: { fromMs, tMs } }, fromMs };
}

/** `7210000` becomes `2:00:10`; `70000` becomes `1:10`. */
export function formatMediaTime(ms: number): string {
	const total = Math.floor(ms / 1000);
	const hours = Math.floor(total / 3600);
	const minutes = Math.floor((total % 3600) / 60);
	const seconds = String(total % 60).padStart(2, '0');
	return hours > 0 ? `${hours}:${String(minutes).padStart(2, '0')}:${seconds}` : `${minutes}:${seconds}`;
}
