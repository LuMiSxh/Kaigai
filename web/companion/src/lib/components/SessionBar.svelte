<script lang="ts">
	import type { Connection } from '#lib/connection.svelte.ts';
	import { isActive } from '#lib/protocol.ts';

	let { conn }: { conn: Connection } = $props();

	let url = $state('');
	const active = $derived(isActive(conn.status));
	const online = $derived(conn.link === 'online');

	function start(event: SubmitEvent) {
		event.preventDefault();
		const value = url.trim();
		if (!value) return;
		conn.send({ type: 'start', url: value });
		url = '';
	}

	async function paste() {
		try {
			url = (await navigator.clipboard.readText()).trim();
		} catch {
			// Clipboard needs a user gesture + permission; ignore if refused.
		}
	}
</script>

{#if active}
	<div class="bar">
		<p class="now" title={conn.streamUrl ?? 'System audio'}>
			{conn.streamUrl ?? 'Desktop system audio'}
		</p>
		<button class="stop" onclick={() => conn.send({ type: 'stop' })} disabled={!online || conn.status === 'stopping'}>
			Stop
		</button>
	</div>
{:else}
	<form class="bar" onsubmit={start}>
		<label class="sr-only" for="stream-url">YouTube link</label>
		<input
			id="stream-url"
			type="url"
			inputmode="url"
			autocomplete="off"
			autocapitalize="off"
			enterkeyhint="go"
			placeholder="Paste a YouTube link…"
			bind:value={url}
			disabled={!online}
		/>
		{#if !url && 'clipboard' in navigator}
			<button type="button" class="ghost" onclick={paste} disabled={!online}>Paste</button>
		{/if}
		<button type="submit" class="go" disabled={!online || !url.trim()}>Start</button>
		<button
			type="button"
			class="ghost"
			title="Subtitle whatever is playing on the desktop"
			onclick={() => conn.send({ type: 'startSystemAudio' })}
			disabled={!online}
		>
			<span aria-hidden="true">🔊</span><span class="wide"> Desktop audio</span>
		</button>
	</form>
{/if}

<style>
	.bar {
		display: flex;
		align-items: center;
		gap: 0.5rem;
		padding: 0.6rem max(0.75rem, var(--safe-left)) 0.6rem max(0.75rem, var(--safe-right));
		border-bottom: 1px solid var(--border);
		background: var(--surface);
	}
	input {
		flex: 1;
		min-width: 0;
		padding: 0.6rem 0.85rem;
		border-radius: 10px;
		border: 1px solid var(--border);
		background: var(--bg);
		outline: none;
	}
	input:focus {
		border-color: var(--accent);
	}
	button {
		padding: 0.6rem 0.9rem;
		border-radius: 10px;
		white-space: nowrap;
	}
	button:disabled {
		opacity: 0.4;
	}
	.go {
		background: var(--accent-fill);
		color: var(--on-accent);
		font-weight: 600;
	}
	.ghost {
		background: var(--raised);
		border: 1px solid var(--border);
	}
	.stop {
		background: var(--danger-bg);
		color: var(--danger);
		border: 1px solid color-mix(in srgb, var(--danger) 40%, transparent);
		font-weight: 600;
	}
	.now {
		flex: 1;
		min-width: 0;
		margin: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		color: var(--muted);
		font-size: 0.9rem;
	}
	@media (max-width: 480px) {
		.wide {
			display: none;
		}
	}
</style>
