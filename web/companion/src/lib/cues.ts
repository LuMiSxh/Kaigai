import type { Cue } from './protocol.ts';

/** Adds cues keeping them ordered by start time, then keeps the latest `max`. */
export function insertCues<T extends Cue>(cues: readonly T[], added: readonly T[], max: number): T[] {
	const next = [...cues];
	for (const cue of added) {
		let at = next.length;
		while (at > 0 && next[at - 1].startMs > cue.startMs) at--;
		next.splice(at, 0, cue);
	}
	return next.length > max ? next.slice(-max) : next;
}

/**
 * The cues to keep when a session starts at `startMs`. A restart partway into
 * the same stream keeps what precedes it; the new run regenerates the rest.
 */
export function cuesAtSessionStart<T extends Cue>(cues: readonly T[], sameStream: boolean, startMs: number): T[] {
	return sameStream && startMs > 0 ? cues.filter((cue) => cue.startMs < startMs) : [];
}
