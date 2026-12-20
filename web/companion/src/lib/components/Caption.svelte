<script lang="ts">
	import { withOpacity } from '#lib/color.ts';
	import type { Appearance } from '#lib/protocol.ts';

	interface Props {
		appearance: Appearance;
		scale: number;
		text?: string;
		stable?: string;
		unstable?: string;
	}

	let { appearance, scale, text = '', stable = '', unstable = '' }: Props = $props();
	const empty = $derived(!text && !stable && !unstable);
</script>

{#if !empty}
	<p
		class="caption"
		aria-live="polite"
		style:--caption-size="{appearance.fontSizePx * scale}px"
		style:font-weight={appearance.fontWeight}
		style:color={appearance.textColor}
		style:background={withOpacity(appearance.backgroundColor, appearance.backgroundOpacity)}
	>
		{#if text}
			{text}
		{:else}
			{stable}{#if unstable}<span class="unstable">{stable ? ' ' : ''}{unstable}</span>{/if}
		{/if}
	</p>
{/if}

<style>
	.caption {
		margin: 0;
		padding: 0.25em 0.6em;
		border-radius: 0.35em;
		font-size: clamp(14px, var(--caption-size), 12vw);
		line-height: 1.3;
		text-align: center;
		text-wrap: balance;
		overflow-wrap: anywhere;
		box-decoration-break: clone;
		-webkit-box-decoration-break: clone;
	}
	.unstable {
		opacity: 0.6;
	}
</style>
