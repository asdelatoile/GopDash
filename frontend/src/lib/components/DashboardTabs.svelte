<script lang="ts">
	import type { DashboardTab } from '$lib/types';
	import AppIcon from '$lib/components/AppIcon.svelte';
	import { resolveLocale, t } from '$lib/locale';
	import { appConfig } from '$lib/config.svelte';
	import { selectTab } from '$lib/tabs.svelte';

	interface Props {
		tabs: DashboardTab[];
		activeTabId: string;
	}

	let { tabs, activeTabId }: Props = $props();
	const locale = $derived(resolveLocale(appConfig.data));

	function label(tab: DashboardTab): string {
		return tab.title?.trim() || tab.id;
	}
</script>

<nav
	class="dashboard-tabs inline-flex max-w-full items-center gap-0.5 rounded-full bg-muted/60 p-0.5 ring-1 ring-border/50"
	aria-label={t('dashboard_tabs', locale)}
>
	{#each tabs as tab (tab.id)}
		<button
			type="button"
			class="dashboard-tab inline-flex h-7 max-w-[9rem] items-center gap-1.5 rounded-full px-2.5 text-xs font-medium transition-colors
				{activeTabId === tab.id
					? 'bg-background text-foreground shadow-sm ring-1 ring-border/60'
					: 'text-muted-foreground hover:text-foreground'}"
			aria-current={activeTabId === tab.id ? 'page' : undefined}
			onclick={() => selectTab(tab.id)}
		>
			{#if tab.icon}
				<AppIcon value={tab.icon} class="size-3.5 opacity-80" alt="" />
			{/if}
			<span class="truncate">{label(tab)}</span>
		</button>
	{/each}
</nav>
