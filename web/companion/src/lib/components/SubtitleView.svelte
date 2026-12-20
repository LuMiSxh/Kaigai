<script lang="ts">
	import type { Connection } from '#lib/connection.svelte.ts';
	import { prefs } from '#lib/prefs.svelte.ts';
	import Caption from './Caption.svelte';

	let { conn }: { conn: Connection } = $props();

	let log = $state<HTMLElement>();
	let pinned = $state(true);

	const current = $derived.by(() => {
		if (!conn.captionVisible) return null;
		if (prefs.showPartials && conn.partial) return conn.partial;
		const last = conn.cues.at(-1);
		return last ? { text: last.text } : null;
	});
	// Render only the recent tail; VOD sessions can hold thousands of cues.
	const history = $derived(conn.cues.slice(-301, -1));

	// Follow new lines unless the user scrolled up to read.
	function onScroll() {
		if (!log) return;
		pinned = log.scrollHeight - log.scrollTop - log.clientHeight < 48;
	}

	$effect(() => {
		void history.length;
		if (pinned && log) log.scrollTop = log.scrollHeight;
	});

	function format(ms: number) {
		const total = Math.floor(ms / 1000);
		const h = Math.floor(total / 3600);
		const m = Math.floor((total % 3600) / 60);
		const s = total % 60;
		const mm = String(m).padStart(h ? 2 : 1, '0');
		return `${h ? `${h}:` : ''}${mm}:${String(s).padStart(2, '0')}`;
	}
</script>

<section class="view">
	<ol class="log" bind:this={log} onscroll={onScroll} style:--scale={prefs.fontScale}>
		{#each history as cue (cue.startMs + cue.text)}
			<li>
				<time>{format(cue.startMs)}</time>
				<span>{cue.text}</span>
			</li>
		{:else}
			<li class="empty">Subtitles will appear here once Kaigai starts.</li>
		{/each}
	</ol>

	{#if !pinned}
		<button class="jump" onclick={() => log && (log.scrollTop = log.scrollHeight)}>↓ Latest</button>
	{/if}

	<div class="current">
		{#if current}
			<Caption appearance={conn.appearance} scale={prefs.fontScale * 1.15} {...current} />
		{/if}
	</div>
</section>

<style>
	.view {
		position: relative;
		display: flex;
		flex-direction: column;
		min-height: 0;
		flex: 1;
	}
	.log {
		flex: 1;
		margin: 0;
		padding: 1rem max(1rem, var(--safe-left)) 0.5rem max(1rem, var(--safe-right));
		overflow-y: auto;
		list-style: none;
		display: flex;
		flex-direction: column;
		gap: 0.65rem;
		mask-image: linear-gradient(to bottom, transparent, black 2.5rem);
		font-size: calc(1.05rem * var(--scale));
		line-height: 1.45;
	}
	.log li {
		display: grid;
		grid-template-columns: 3.6em 1fr;
		gap: 0.6rem;
		color: var(--muted);
	}
	.log li:last-child {
		color: var(--text);
	}
	.log li.empty {
		display: block;
		margin: auto;
		text-align: center;
		color: var(--muted);
	}
	time {
		font-variant-numeric: tabular-nums;
		font-size: 0.75em;
		padding-top: 0.25em;
		opacity: 0.6;
	}
	.current {
		min-height: 6.5rem;
		display: grid;
		place-items: center;
		padding: 0.75rem max(1rem, var(--safe-left)) 1rem max(1rem, var(--safe-right));
		border-top: 1px solid var(--border);
		background: var(--surface);
	}
	.jump {
		position: absolute;
		right: 1rem;
		bottom: 7.5rem;
		padding: 0.45rem 0.9rem;
		border-radius: 999px;
		background: var(--raised);
		border: 1px solid var(--border-strong);
		font-size: 0.85rem;
	}
</style>
