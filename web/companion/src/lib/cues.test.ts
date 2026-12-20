import { describe, expect, it } from 'vitest';
import { cuesAtSessionStart, insertCues } from './cues.ts';

const cue = (startMs: number) => ({ startMs, endMs: startMs + 500, text: String(startMs) });
const starts = (cues: { startMs: number }[]) => cues.map((c) => c.startMs);

describe('insertCues', () => {
	it('appends in order and slots earlier cues in by start time', () => {
		const merged = insertCues([cue(1000), cue(9000)], [cue(5000), cue(12000), cue(300)], 100);
		expect(starts(merged)).toEqual([300, 1000, 5000, 9000, 12000]);
	});

	it('keeps the latest cues by time when over the limit', () => {
		const merged = insertCues([cue(2000), cue(3000)], [cue(1000), cue(4000)], 3);
		expect(starts(merged)).toEqual([2000, 3000, 4000]);
	});
});

describe('cuesAtSessionStart', () => {
	const cues = [cue(1000), cue(5000), cue(9000)];

	it('keeps only earlier cues when restarting partway into the same stream', () => {
		expect(starts(cuesAtSessionStart(cues, true, 5000))).toEqual([1000]);
	});

	it('clears for a different stream or a start from the beginning', () => {
		expect(cuesAtSessionStart(cues, false, 5000)).toEqual([]);
		expect(cuesAtSessionStart(cues, true, 0)).toEqual([]);
	});
});
