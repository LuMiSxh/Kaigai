<script lang="ts">
	import { onMount } from 'svelte';
	import { dev } from '$app/env';
	import SessionBar from '#lib/components/SessionBar.svelte';
	import SettingsSheet from '#lib/components/SettingsSheet.svelte';
	import SubtitleView from '#lib/components/SubtitleView.svelte';
	import WatchView from '#lib/components/WatchView.svelte';
	import { Connection } from '#lib/connection.svelte.ts';
	import { prefs, type Mode } from '#lib/prefs.svelte.ts';
	import { STATUS_LABEL, isActive } from '#lib/protocol.ts';
	import { keepScreenAwake } from '#lib/wakelock.ts';

	const conn = new Connection();
	let settingsOpen = $state(false);

	const active = $derived(isActive(conn.status));
	const pill = $derived.by(() => {
		if (conn.link === 'online') return { label: STATUS_LABEL[conn.status], tone: conn.status };
		if (conn.link === 'unauthorized') return { label: 'Not paired', tone: 'failed' };
		return { label: 'Desktop offline', tone: 'offline' };
	});

	onMount(() => {
		conn.start();
		if (window.isSecureContext && 'serviceWorker' in navigator) {
			navigator.serviceWorker
				.register(new URL('service-worker.js', document.baseURI), { type: dev ? 'module' : 'classic' })
				.catch((error) => console.warn('service worker registration failed', error));
		}
		return () => conn.stop();
	});

	$effect(() => {
		if (prefs.keepAwake && active) return keepScreenAwake();
	});

	function setMode(mode: Mode) {
		prefs.mode = mode;
		prefs.save();
	}
</script>

<main>
	<header>
		<div class="brand">
			<img src="icons/icon-192.png" alt="" width="28" height="28" />
			<span>Kaigai</span>
			<span class="pill" data-tone={pill.tone}>{pill.label}</span>
		</div>
		<div class="actions">
			<div class="segmented" role="tablist" aria-label="Mode">
				<button role="tab" aria-selected={prefs.mode === 'subtitles'} onclick={() => setMode('subtitles')}>Subtitles</button>
				<button role="tab" aria-selected={prefs.mode === 'watch'} onclick={() => setMode('watch')}>Watch</button>
			</div>
			<button class="icon" onclick={() => (settingsOpen = true)} aria-label="Settings">⚙︎</button>
		</div>
	</header>

	{#if conn.link === 'unauthorized'}
		<div class="center">
			{#if conn.route === 'websocket'}
				<h1>Pair with Kaigai</h1>
				<p>Open <strong>Kaigai → Settings → Companion</strong> on your desktop and scan the QR code, or enter the pairing code in Settings.</p>
				<button class="primary" onclick={() => (settingsOpen = true)}>Enter pairing code</button>
			{:else}
				<h1>{conn.route === 'webrtc' ? 'Pairing expired' : 'Pair with Kaigai'}</h1>
				{#if conn.pairNotice}
					<p class="notice">{conn.pairNotice}</p>
				{:else if conn.route === 'webrtc'}
					<p class="notice">Pairing expired — scan the new QR code.</p>
				{/if}
				<p>
					Open <strong>Kaigai</strong> on your Mac, then go to <strong>Settings → Access → Companion</strong> and scan the QR code
					with your iPhone camera. Both devices need to be on the same Wi-Fi.
				</p>
			{/if}
		</div>
	{:else}
		<SessionBar {conn} />

		{#if conn.link === 'offline'}
			<p class="banner">
				Can't reach Kaigai on your desktop{conn.route === 'webrtc' ? ' — check that you are on the same Wi-Fi' : ''}. Reconnecting…
			</p>
		{/if}
		{#if conn.error}
			<p class="banner error">{conn.error}</p>
		{/if}

		{#if prefs.mode === 'watch'}
			<WatchView {conn} />
		{:else}
			<SubtitleView {conn} />
		{/if}
	{/if}
</main>

<SettingsSheet {conn} bind:open={settingsOpen} />

<style>
	main {
		height: 100dvh;
		display: flex;
		flex-direction: column;
	}
	header {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 0.75rem;
		padding: calc(var(--safe-top) + 0.5rem) max(0.75rem, var(--safe-right)) 0.5rem max(0.75rem, var(--safe-left));
		background: var(--surface);
		border-bottom: 1px solid var(--border);
	}
	.brand {
		display: flex;
		align-items: center;
		gap: 0.5rem;
		font-weight: 700;
		min-width: 0;
	}
	.brand img {
		border-radius: 7px;
	}
	.pill {
		padding: 0.15rem 0.55rem;
		border-radius: 999px;
		font-size: 0.75rem;
		font-weight: 600;
		background: var(--raised);
		color: var(--muted);
		white-space: nowrap;
	}
	.pill[data-tone='running'] {
		color: var(--success);
		background: #1f291a;
	}
	.pill[data-tone='starting'],
	.pill[data-tone='loading'],
	.pill[data-tone='buffering'],
	.pill[data-tone='reconnecting'] {
		color: var(--warning);
		background: #302414;
	}
	.pill[data-tone='failed'],
	.pill[data-tone='offline'] {
		color: var(--danger);
		background: var(--danger-bg);
	}
	.actions {
		display: flex;
		align-items: center;
		gap: 0.5rem;
	}
	.segmented {
		display: flex;
		padding: 3px;
		border-radius: 11px;
		background: var(--bg);
		border: 1px solid var(--border);
	}
	.segmented button {
		padding: 0.35rem 0.8rem;
		border-radius: 8px;
		font-size: 0.85rem;
		color: var(--muted);
	}
	.segmented button[aria-selected='true'] {
		background: var(--raised);
		color: var(--text);
		font-weight: 600;
	}
	.icon {
		width: 2.2rem;
		height: 2.2rem;
		border-radius: 50%;
		background: var(--raised);
		font-size: 1.05rem;
	}
	.banner {
		margin: 0;
		padding: 0.5rem 1rem;
		font-size: 0.85rem;
		text-align: center;
		background: #302414;
		color: var(--warning);
	}
	.banner.error {
		background: var(--danger-bg);
		color: var(--danger);
	}
	.center {
		margin: auto;
		max-width: 26rem;
		padding: 1.5rem;
		text-align: center;
		line-height: 1.5;
		color: var(--muted);
	}
	.center h1 {
		color: var(--text);
		font-size: 1.4rem;
	}
	.notice {
		color: var(--danger);
		font-weight: 600;
	}
	.primary {
		margin-top: 0.5rem;
		padding: 0.65rem 1.2rem;
		border-radius: 10px;
		background: var(--accent-fill);
		color: var(--on-accent);
		font-weight: 600;
	}
</style>
