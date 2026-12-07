<script lang="ts">
	import type { WidgetConfig } from '$lib/types';
	import { CardHeader, CardTitle } from '$lib/components/ui/card/index.js';
	import AppIcon from '$lib/components/AppIcon.svelte';
	import { defaultWidgetIcon } from '$lib/icons';

	interface Props {
		widget: WidgetConfig;
		title: string;
		/** Overrides widget.header_url (e.g. Jellyfin falls back to services.yaml url) */
		headerUrl?: string | null;
	}

	let { widget, title, headerUrl }: Props = $props();

	const icon = $derived(widget.icon ?? defaultWidgetIcon(widget.type));
	const showHeader = $derived(widget.show_header !== false);
	const href = $derived(headerUrl ?? widget.header_url ?? null);
</script>

{#if showHeader}
	<CardHeader class="widget-header">
		{#if href}
			<a
				{href}
				target="_blank"
				rel="noopener noreferrer"
				class="block min-w-0 rounded-sm outline-none focus-visible:ring-2 focus-visible:ring-ring"
				onclick={(e) => e.stopPropagation()}
			>
				<CardTitle class="flex items-center gap-2 cursor-pointer">
					<AppIcon value={icon} class="size-4" alt={title} />
					{title}
				</CardTitle>
			</a>
		{:else}
			<CardTitle class="flex items-center gap-2">
				<AppIcon value={icon} class="size-4" alt={title} />
				{title}
			</CardTitle>
		{/if}
	</CardHeader>
{/if}
