import { describe, expect, it } from 'vitest';
import { formatMediaTime, NO_SEEK, planSeek } from './seek.ts';

const HOUR = 3_600_000;

describe('planSeek', () => {
	it('stays quiet while the playhead is inside the transcribed range', () => {
		expect(planSeek(NO_SEEK, 5 * 60_000, 0, 9 * 60_000, 0).fromMs).toBeNull();
		expect(planSeek(NO_SEEK, 9 * 60_000 + 29_000, 0, 9 * 60_000, 0).fromMs).toBeNull();
	});

	it('requests a restart two seconds before a playhead resting far ahead', () => {
		const first = planSeek(NO_SEEK, 2 * HOUR, 0, 9 * 60_000, 1000);
		expect(first.fromMs).toBeNull();
		const settled = planSeek(first.state, 2 * HOUR, 0, 9 * 60_000, 1900);
		expect(settled.fromMs).toBe(2 * HOUR - 2000);
	});

	it('does not request while the playhead keeps scrubbing', () => {
		let state = NO_SEEK;
		for (let step = 0; step < 10; step++) {
			const plan = planSeek(state, HOUR + step * 20_000, 0, 9 * 60_000, step * 300);
			expect(plan.fromMs).toBeNull();
			state = plan.state;
		}
	});

	it('requests when the playhead rests behind the start offset', () => {
		const first = planSeek(NO_SEEK, 10 * 60_000, 2 * HOUR, 2 * HOUR + 60_000, 0);
		const settled = planSeek(first.state, 10 * 60_000, 2 * HOUR, 2 * HOUR + 60_000, 900);
		expect(settled.fromMs).toBe(10 * 60_000 - 2000);
	});

	it('does not ask again until the desktop confirms or the playhead moves on', () => {
		const asked = planSeek(planSeek(NO_SEEK, 2 * HOUR, 0, 9 * 60_000, 0).state, 2 * HOUR, 0, 9 * 60_000, 900);
		expect(planSeek(asked.state, 2 * HOUR + 1000, 0, 9 * 60_000, 5000).fromMs).toBeNull();

		const elsewhere = planSeek(asked.state, 3 * HOUR, 0, 9 * 60_000, 6000);
		const again = planSeek(elsewhere.state, 3 * HOUR, 0, 9 * 60_000, 6900);
		expect(again.fromMs).toBe(3 * HOUR - 2000);

		const landed = planSeek(asked.state, 2 * HOUR, 2 * HOUR - 2000, 2 * HOUR + 5000, 7000);
		expect(landed.state.requested).toBeNull();
	});
});

describe('formatMediaTime', () => {
	it('formats minutes and hours', () => {
		expect(formatMediaTime(70_000)).toBe('1:10');
		expect(formatMediaTime(2 * HOUR + 10_000)).toBe('2:00:10');
	});
});
