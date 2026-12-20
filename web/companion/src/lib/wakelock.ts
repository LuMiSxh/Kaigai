/** Keep the screen on while subtitles are showing (secure contexts only). */
export function keepScreenAwake(): () => void {
	if (!('wakeLock' in navigator)) return () => {};
	let sentinel: WakeLockSentinel | null = null;
	let released = false;
	const acquire = async () => {
		if (released || document.visibilityState !== 'visible') return;
		try {
			sentinel = await navigator.wakeLock.request('screen');
		} catch {
			// Denied (low battery, insecure context): nothing to do.
		}
	};
	// The lock is dropped whenever the page is hidden; take it again on return.
	const onVisible = () => void acquire();
	document.addEventListener('visibilitychange', onVisible);
	void acquire();
	return () => {
		released = true;
		document.removeEventListener('visibilitychange', onVisible);
		void sentinel?.release();
	};
}
