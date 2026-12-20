<script lang="ts">
	import type { Connection } from '#lib/connection.svelte.ts';
	import { prefs } from '#lib/prefs.svelte.ts';

	let { conn, open = $bindable(false) }: { conn: Connection; open: boolean } = $props();

	let dialog = $state<HTMLDialogElement>();
	let token = $state('');
	const secure = window.isSecureContext;
	const standalone =
		matchMedia('(display-mode: standalone)').matches ||
		(navigator as Navigator & { standalone?: boolean }).standalone === true;

	$effect(() => {
		if (!dialog) return;
		if (open && !dialog.open) dialog.showModal();
		if (!open && dialog.open) dialog.close();
	});

	const pairedHosts = $derived(
		conn.pairing ? [...conn.pairing.hosts, ...(conn.pairing.hostname ? [conn.pairing.hostname] : [])].join(', ') : ''
	);

	function forget() {
		conn.forgetPairing();
		open = false;
	}

	function saveToken(event: SubmitEvent) {
		event.preventDefault();
		if (!token.trim()) return;
		conn.setToken(token);
		token = '';
		open = false;
	}
</script>

<dialog bind:this={dialog} onclose={() => (open = false)} onclick={(e) => e.target === dialog && (open = false)}>
	<div class="sheet">
		<header>
			<h2>Settings</h2>
			<button class="close" onclick={() => (open = false)} aria-label="Close">✕</button>
		</header>

		<section>
			<label class="row">
				<span>Text size <small>{Math.round(prefs.fontScale * 100)}%</small></span>
				<input type="range" min="0.6" max="2" step="0.05" bind:value={prefs.fontScale} onchange={() => prefs.save()} />
			</label>
			<label class="row toggle">
				<span>Live partial lines<small>Faster, but text still changes while you read</small></span>
				<input type="checkbox" bind:checked={prefs.showPartials} onchange={() => prefs.save()} />
			</label>
			<label class="row toggle">
				<span>Keep screen on<small>{secure ? 'While this page is open' : 'Needs HTTPS (Tailscale)'}</small></span>
				<input type="checkbox" bind:checked={prefs.keepAwake} onchange={() => prefs.save()} disabled={!secure} />
			</label>
		</section>

		<section class="info">
			<p><span>Desktop</span><span>{conn.desktopVersion ? `Kaigai ${conn.desktopVersion}` : '—'}</span></p>
			<p><span>Connection</span><span>{conn.route === 'webrtc' ? 'Direct WebRTC' : 'Local network'}</span></p>
			{#if conn.pairing}
				<p><span>Paired desktop</span><span class="hosts">{pairedHosts}</span></p>
			{/if}
			<p><span>Offline cache</span><span>{secure ? 'On' : 'Off (needs HTTPS)'}</span></p>
			{#if !standalone}
				<p class="hint">Tip: tap <strong>Share → Add to Home Screen</strong> to use Kaigai like an app.</p>
			{/if}
		</section>

		{#if conn.route === 'webrtc'}
			<button class="forget" onclick={forget}>Forget pairing</button>
		{:else if conn.route === 'websocket'}
		<form class="pair" onsubmit={saveToken}>
			<label for="token">Pairing code</label>
			<div>
				<input id="token" autocomplete="off" autocapitalize="off" placeholder="From Kaigai → Settings → Companion" bind:value={token} />
				<button type="submit" disabled={!token.trim()}>Pair</button>
			</div>
		</form>
		{/if}
	</div>
</dialog>

<style>
	dialog {
		width: min(28rem, 100vw);
		max-height: 90dvh;
		margin: auto auto 0;
		padding: 0;
		border: 1px solid var(--border);
		border-radius: 20px 20px 0 0;
		background: var(--surface);
		color: var(--text);
	}
	@media (min-width: 640px) {
		dialog {
			margin: auto;
			border-radius: 20px;
		}
	}
	dialog::backdrop {
		background: rgb(0 0 0 / 0.55);
	}
	.sheet {
		display: flex;
		flex-direction: column;
		gap: 1.25rem;
		padding: 1.1rem 1.25rem max(1.25rem, var(--safe-bottom));
	}
	header {
		display: flex;
		justify-content: space-between;
		align-items: center;
	}
	h2 {
		margin: 0;
		font-size: 1.15rem;
	}
	.close {
		width: 2rem;
		height: 2rem;
		border-radius: 50%;
		background: var(--raised);
	}
	section {
		display: flex;
		flex-direction: column;
		gap: 0.9rem;
	}
	.row {
		display: flex;
		flex-direction: column;
		gap: 0.4rem;
	}
	.row.toggle {
		flex-direction: row;
		justify-content: space-between;
		align-items: center;
		gap: 1rem;
	}
	.row span {
		display: flex;
		flex-direction: column;
	}
	.row:not(.toggle) span {
		flex-direction: row;
		justify-content: space-between;
	}
	small {
		color: var(--muted);
		font-size: 0.8rem;
	}
	input[type='range'] {
		accent-color: var(--accent-fill);
	}
	input[type='checkbox'] {
		appearance: none;
		flex: none;
		width: 2.9rem;
		height: 1.75rem;
		border-radius: 999px;
		background: var(--raised);
		border: 1px solid var(--border-strong);
		position: relative;
		transition: background 0.15s;
	}
	input[type='checkbox']::after {
		content: '';
		position: absolute;
		top: 2px;
		left: 2px;
		width: 1.35rem;
		height: 1.35rem;
		border-radius: 50%;
		background: var(--muted);
		transition: translate 0.15s, background 0.15s;
	}
	input[type='checkbox']:checked {
		background: var(--accent-fill);
		border-color: var(--accent-fill);
	}
	input[type='checkbox']:checked::after {
		translate: 1.15rem 0;
		background: var(--on-accent);
	}
	input[type='checkbox']:disabled {
		opacity: 0.4;
	}
	.info p {
		display: flex;
		justify-content: space-between;
		margin: 0;
		font-size: 0.9rem;
	}
	.info p span:first-child {
		color: var(--muted);
	}
	.info .hint {
		display: block;
		color: var(--muted);
	}
	.info .hosts {
		text-align: right;
		overflow-wrap: anywhere;
		margin-left: 1rem;
	}
	.forget {
		padding: 0.55rem 1rem;
		border-radius: 10px;
		background: var(--danger-bg);
		color: var(--danger);
		border: 1px solid var(--border);
	}
	.pair {
		display: flex;
		flex-direction: column;
		gap: 0.4rem;
		font-size: 0.9rem;
	}
	.pair div {
		display: flex;
		gap: 0.5rem;
	}
	.pair input {
		flex: 1;
		min-width: 0;
		padding: 0.55rem 0.8rem;
		border-radius: 10px;
		border: 1px solid var(--border);
		background: var(--bg);
	}
	.pair button {
		padding: 0.55rem 1rem;
		border-radius: 10px;
		background: var(--raised);
		border: 1px solid var(--border);
	}
	.pair button:disabled {
		opacity: 0.4;
	}
</style>
