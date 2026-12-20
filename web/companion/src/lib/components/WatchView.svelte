<script lang="ts">
	import { onDestroy } from 'svelte';
	import type { ArrivedCue, Connection } from '#lib/connection.svelte.ts';
	import { prefs } from '#lib/prefs.svelte.ts';
	import { formatMediaTime, NO_SEEK, planSeek, type SeekState } from '#lib/seek.ts';
	import { loadYouTubeApi, playerIsLive, youtubeVideoId } from '#lib/youtube.ts';
	import Caption from './Caption.svelte';

	let { conn }: { conn: Connection } = $props();

	const TICK_MS = 150;
	/** Keep short cues on screen long enough to read. */
	const MIN_CUE_MS = 1800;
	/** Live: hide a caption this long after it arrived with nothing newer. */
	const LIVE_HOLD_MS = 6000;
	/** VOD: resume once subtitles are this far ahead of the playhead. */
	const RESUME_AHEAD_MS = 4000;

	let host = $state<HTMLElement>();
	let frame = $state<HTMLElement>();
	let player: YT.Player | null = null;
	let ready = $state(false);
	let loadError = $state<string | null>(null);
	let playing = $state(false);
	let positionMs = $state(0);
	let durationMs = $state(0);
	let live = $state<boolean | null>(null);
	let filled = $state(false);
	let waitingForSubs = $state(false);
	let seekState = $state.raw<SeekState>(NO_SEEK);
	let now = $state(performance.now());

	const videoId = $derived(youtubeVideoId(conn.streamUrl));
	/** Where transcription is (about to be) restarted, if the playhead left the transcribed range. */
	const transcribingFromMs = $derived(seekState.requested?.fromMs ?? (conn.startMs > 0 ? conn.startMs : null));
	const badge = $derived.by(() => {
		if (transcribingFromMs !== null && (waitingForSubs || seekState.requested)) {
			return `Transcribing from ${formatMediaTime(transcribingFromMs)}…`;
		}
		if (!waitingForSubs) return null;
		const aheadS = Math.max(0, Math.round((positionMs - prefs.vodOffsetMs - conn.processedMs) / 1000));
		return `Waiting for subtitles (${aheadS} s ahead)…`;
	});
	const behindLiveS = $derived(live ? Math.max(0, (durationMs - positionMs) / 1000) : 0);

	/** VOD: the cue under the playhead, by media time. */
	function cueAt(cues: ArrivedCue[], tMs: number): ArrivedCue | null {
		for (let i = cues.length - 1; i >= 0; i--) {
			const cue = cues[i];
			if (cue.startMs > tMs) continue;
			return tMs < Math.max(cue.endMs, cue.startMs + MIN_CUE_MS) ? cue : null;
		}
		return null;
	}

	const caption = $derived.by(() => {
		if (live === false) {
			const cue = cueAt(conn.cues, positionMs - prefs.vodOffsetMs);
			return cue ? { text: cue.text } : null;
		}
		// Live (or unknown): show what the desktop just produced.
		if (!conn.captionVisible) return null;
		if (prefs.showPartials && conn.partial) return conn.partial;
		const last = conn.cues.at(-1);
		if (!last || now - last.arrivedAt > LIVE_HOLD_MS) return null;
		return { text: last.text };
	});

	$effect(() => {
		const id = videoId;
		if (!id || !host) return;
		if (player) {
			player.loadVideoById(id);
			return;
		}
		let cancelled = false;
		loadYouTubeApi()
			.then((yt) => {
				if (cancelled || !host) return;
				const mount = document.createElement('div');
				host.replaceChildren(mount);
				player = new yt.Player(mount, {
					videoId: id,
					width: '100%',
					height: '100%',
					playerVars: {
						playsinline: 1,
						// Native fullscreen would hide our caption overlay.
						fs: 0,
						rel: 0,
						iv_load_policy: 3,
						cc_load_policy: 0
					},
					events: {
						onReady: () => (ready = true),
						onStateChange: (event) => {
							playing = event.data === yt.PlayerState.PLAYING;
						}
					}
				});
			})
			.catch((error: Error) => (loadError = error.message));
		return () => {
			cancelled = true;
		};
	});

	const timer = setInterval(() => {
		now = performance.now();
		if (!player || !ready) return;
		positionMs = player.getCurrentTime() * 1000;
		durationMs = player.getDuration() * 1000;
		live ??= playerIsLive(player);
		if (live === false) {
			holdForSubtitles();
			restartTranscriptionAtPlayhead();
		}
	}, TICK_MS);

	/** VOD: jump the desktop's transcription to a playhead it has not reached. */
	function restartTranscriptionAtPlayhead() {
		const active = conn.status === 'running' || conn.status === 'buffering';
		// `processedMs` is 0 until the first progress after a reconnect.
		if (!conn.canSeek || !active || conn.processedMs === 0) return;
		const plan = planSeek(seekState, positionMs - prefs.vodOffsetMs, conn.startMs, conn.processedMs, performance.now());
		seekState = plan.state;
		if (plan.fromMs !== null) conn.seek(plan.fromMs);
	}

	/** VOD: pause while the desktop is still transcribing ahead of the playhead. */
	function holdForSubtitles() {
		if (!player) return;
		const active = conn.status === 'running' || conn.status === 'buffering';
		const t = positionMs - prefs.vodOffsetMs;
		if (!waitingForSubs && playing && active && t > conn.processedMs + 500) {
			waitingForSubs = true;
			player.pauseVideo();
		} else if (waitingForSubs && (!active || conn.processedMs > t + RESUME_AHEAD_MS)) {
			waitingForSubs = false;
			player.playVideo();
		}
	}

	function shift(seconds: number) {
		if (!player) return;
		const target = player.getCurrentTime() + seconds;
		player.seekTo(live ? Math.min(target, player.getDuration()) : Math.max(0, target), true);
	}

	/** Live: sit far enough behind the edge that captions line up with speech. */
	function matchLatency() {
		if (!player) return;
		const behind = conn.latencyMs / 1000 + 1;
		player.seekTo(Math.max(0, player.getDuration() - behind), true);
	}

	async function toggleFill() {
		filled = !filled;
		// iPadOS supports element fullscreen (keeps our overlay); iPhone doesn't,
		// so the CSS "fill" layout is the fallback there.
		const el = frame as (HTMLElement & { webkitRequestFullscreen?: () => void }) | undefined;
		const doc = document as Document & { webkitExitFullscreen?: () => void; webkitFullscreenElement?: Element };
		try {
			if (filled) {
				if (el?.requestFullscreen) await el.requestFullscreen();
				else el?.webkitRequestFullscreen?.();
			} else if (document.fullscreenElement ?? doc.webkitFullscreenElement) {
				if (document.exitFullscreen) await document.exitFullscreen();
				else doc.webkitExitFullscreen?.();
			}
		} catch {
			// CSS fill already applied.
		}
	}

	function onFullscreenChange() {
		const doc = document as Document & { webkitFullscreenElement?: Element };
		if (!(document.fullscreenElement ?? doc.webkitFullscreenElement)) filled = false;
	}

	$effect(() => {
		// Safari still fires only the prefixed event on some versions.
		const events = ['fullscreenchange', 'webkitfullscreenchange'];
		for (const name of events) document.addEventListener(name, onFullscreenChange);
		return () => {
			for (const name of events) document.removeEventListener(name, onFullscreenChange);
		};
	});

	onDestroy(() => {
		clearInterval(timer);
		player?.destroy();
	});

	function nudgeOffset(ms: number) {
		prefs.vodOffsetMs += ms;
		prefs.save();
	}
</script>

<section class="watch">
	{#if !videoId}
		<div class="placeholder">
			<p><strong>No YouTube video in this session.</strong></p>
			<p>Paste a YouTube link above and press Start: Kaigai on your desktop listens, this device plays the video with synced subtitles.</p>
			{#if conn.streamUrl}
				<p class="muted">This link can't be embedded. Switch to Subtitles mode.</p>
			{/if}
		</div>
	{:else}
		<div class={["frame", { filled }]} bind:this={frame}>
			<div class="video">
				<div class="host" bind:this={host}></div>
				<div class="overlay" style:--scale={prefs.fontScale}>
					{#if caption}
						<Caption appearance={conn.appearance} scale={prefs.fontScale * (filled ? 1.1 : 0.85)} {...caption} />
					{/if}
				</div>
				{#if badge}
					<div class="badge">{badge}</div>
				{/if}
			</div>
			{#if filled}
				<button class="exit" onclick={toggleFill} aria-label="Exit full screen">✕</button>
			{/if}
		</div>

		{#if loadError}
			<p class="error">{loadError}</p>
		{/if}

		<div class="controls">
			{#if live}
				<div class="group">
					<span class="label">Video {behindLiveS < 1 ? 'at live edge' : `${behindLiveS.toFixed(0)} s behind live`}</span>
					<button onclick={() => shift(-5)}>−5 s</button>
					<button onclick={() => shift(-1)}>−1 s</button>
					<button onclick={() => shift(1)}>+1 s</button>
					<button class="primary" onclick={matchLatency} disabled={!conn.latencyMs}>Sync to subtitles</button>
				</div>
			{:else if live === false}
				<div class="group">
					<span class="label">Subtitle offset {(prefs.vodOffsetMs / 1000).toFixed(1)} s</span>
					<button onclick={() => nudgeOffset(-500)}>Earlier</button>
					<button onclick={() => nudgeOffset(500)}>Later</button>
					{#if prefs.vodOffsetMs}<button onclick={() => nudgeOffset(-prefs.vodOffsetMs)}>Reset</button>{/if}
				</div>
			{/if}
			<button class="fill" onclick={toggleFill}>⛶ Fill screen</button>
		</div>
	{/if}
</section>

<style>
	.watch {
		flex: 1;
		min-height: 0;
		display: flex;
		flex-direction: column;
		gap: 0.75rem;
		padding: 0.75rem max(0.75rem, var(--safe-left)) max(0.75rem, var(--safe-bottom)) max(0.75rem, var(--safe-right));
		overflow-y: auto;
	}
	.frame {
		display: grid;
		place-items: center;
	}
	.video {
		position: relative;
		width: 100%;
		aspect-ratio: 16 / 9;
		max-height: 70dvh;
		background: #000;
		border-radius: var(--radius);
		overflow: hidden;
	}
	.host,
	.host :global(iframe) {
		position: absolute;
		inset: 0;
		width: 100%;
		height: 100%;
		border: 0;
	}
	.overlay {
		position: absolute;
		left: 5%;
		right: 5%;
		bottom: 7%;
		display: flex;
		justify-content: center;
		/* Let taps reach the YouTube controls underneath. */
		pointer-events: none;
	}
	.frame.filled {
		position: fixed;
		inset: 0;
		z-index: 50;
		background: #000;
	}
	.frame.filled .video {
		width: min(100vw, calc(100dvh * 16 / 9));
		max-height: 100dvh;
		border-radius: 0;
	}
	.frame.filled .overlay {
		bottom: 12%;
	}
	.exit {
		position: absolute;
		top: max(0.75rem, var(--safe-top));
		right: max(0.75rem, var(--safe-right));
		width: 2.5rem;
		height: 2.5rem;
		border-radius: 50%;
		background: rgb(0 0 0 / 0.5);
		opacity: 0.7;
	}
	.badge {
		position: absolute;
		top: 0.75rem;
		left: 50%;
		translate: -50% 0;
		padding: 0.35rem 0.8rem;
		border-radius: 999px;
		background: rgb(0 0 0 / 0.7);
		color: var(--warning);
		font-size: 0.85rem;
		pointer-events: none;
	}
	.controls {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: 0.5rem;
	}
	.group {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 0.4rem;
	}
	.label {
		color: var(--muted);
		font-size: 0.85rem;
		margin-right: 0.25rem;
		font-variant-numeric: tabular-nums;
	}
	.controls button {
		padding: 0.5rem 0.8rem;
		border-radius: 10px;
		background: var(--raised);
		border: 1px solid var(--border);
		font-size: 0.9rem;
	}
	.controls button.primary {
		background: var(--accent-fill);
		color: var(--on-accent);
		font-weight: 600;
	}
	.controls button:disabled {
		opacity: 0.4;
	}
	.placeholder {
		margin: auto;
		max-width: 28rem;
		text-align: center;
		color: var(--muted);
		line-height: 1.5;
	}
	.placeholder strong {
		color: var(--text);
	}
	.muted {
		opacity: 0.8;
	}
	.error {
		margin: 0;
		color: var(--danger);
	}
</style>
