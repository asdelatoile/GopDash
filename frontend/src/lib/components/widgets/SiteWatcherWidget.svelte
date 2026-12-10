<script lang="ts">
	import type { WidgetConfig, SiteWatcherStatus, SiteWatcherDomain } from '$lib/types';
	import { CardContent } from '$lib/components/ui/card/index.js';
	import WidgetHeader from '$lib/components/WidgetHeader.svelte';
	import { onDestroy, onMount } from 'svelte';
	import { api } from '$lib/api';
	import { appConfig } from '$lib/config.svelte';
	import { resolveLocale, t } from '$lib/locale';

	interface Props {
		widget: Extract<WidgetConfig, { type: 'sitewatcher' }>;
	}

	type PeriodDays = 1 | 7 | 30;

	const PERIODS: { days: PeriodDays; label: string }[] = [
		{ days: 1, label: '24h' },
		{ days: 7, label: '7d' },
		{ days: 30, label: '30d' }
	];

	let { widget }: Props = $props();

	let status = $state<SiteWatcherStatus | null>(null);
	let error = $state<string | null>(null);
	let loading = $state(true);
	let selectedDays = $state<PeriodDays>(1);
	let timer: ReturnType<typeof setInterval> | null = null;

	const locale = $derived(resolveLocale(appConfig.data));
	const configured = $derived(appConfig.data?.sitewatcher_configured ?? false);
	const storageKey = $derived(`gopdash.sitewatcher.days.${widget.id}`);

	function normalizeDays(value: number | undefined | null): PeriodDays {
		if (value === 7 || value === 30) return value;
		return 1;
	}

	async function load(force = false) {
		if (!configured) {
			loading = false;
			return;
		}
		try {
			status = await api.getSiteWatcherStatus(widget.id, {
				days: selectedDays,
				force
			});
			error = null;
		} catch (e) {
			error = e instanceof Error ? e.message : t('sitewatcher_error', locale);
		} finally {
			loading = false;
		}
	}

	async function selectPeriod(days: PeriodDays, e?: Event) {
		e?.stopPropagation();
		if (selectedDays === days) return;
		selectedDays = days;
		try {
			localStorage.setItem(storageKey, String(days));
		} catch {
			/* ignore */
		}
		loading = true;
		await load(true);
	}

	onMount(() => {
		let initial = normalizeDays(widget.days);
		try {
			const saved = localStorage.getItem(storageKey);
			if (saved === '1' || saved === '7' || saved === '30') {
				initial = Number(saved) as PeriodDays;
			}
		} catch {
			/* ignore */
		}
		selectedDays = initial;
		void load();
		const secs = Math.max(widget.refresh_seconds ?? appConfig.data?.refresh_interval ?? 60, 30);
		timer = setInterval(() => void load(), secs * 1000);
	});

	onDestroy(() => {
		if (timer) clearInterval(timer);
	});

	function summaryLabel(s: SiteWatcherStatus): string {
		if (s.down_count > 0) {
			return t('sitewatcher_summary_down', locale).replace('{count}', String(s.down_count));
		}
		if (s.attention_count > 0) {
			return t('sitewatcher_summary_attention', locale).replace(
				'{count}',
				String(s.attention_count)
			);
		}
		if (s.domain_count === 0) return t('sitewatcher_no_domains', locale);
		return t('sitewatcher_summary_healthy', locale);
	}

	function summaryTone(s: SiteWatcherStatus): string {
		if (s.down_count > 0) return 'text-destructive';
		if (s.attention_count > 0) return 'text-amber-600 dark:text-amber-400';
		return 'text-emerald-600 dark:text-emerald-400';
	}

	function stateDot(state: string): string {
		if (state === 'down') return 'bg-destructive';
		if (state === 'attention') return 'bg-amber-500';
		if (state === 'healthy') return 'bg-emerald-500';
		return 'bg-muted-foreground/50';
	}

	function sparkClass(bar: number): string {
		if (bar === 1) return 'bg-emerald-500/80';
		if (bar === 2) return 'bg-destructive/80';
		if (bar === 3) return 'bg-amber-500/80';
		return 'bg-muted-foreground/25';
	}

	function formatPercent(value: number | null | undefined): string {
		if (value == null || Number.isNaN(value)) return '—';
		return `${new Intl.NumberFormat(locale, { maximumFractionDigits: 1 }).format(value)}%`;
	}

	function formatLatency(ms: number | null | undefined): string {
		if (ms == null || Number.isNaN(ms)) return '';
		return `${Math.round(ms)} ms`;
	}

	function formatRelative(iso: string | null | undefined): string {
		if (!iso) return '';
		const date = new Date(iso);
		if (Number.isNaN(date.getTime())) return '';
		const diffSec = Math.round((Date.now() - date.getTime()) / 1000);
		const rtf = new Intl.RelativeTimeFormat(locale, { numeric: 'auto' });
		const abs = Math.abs(diffSec);
		if (abs < 60) return rtf.format(-diffSec, 'second');
		if (abs < 3600) return rtf.format(-Math.round(diffSec / 60), 'minute');
		if (abs < 86400) return rtf.format(-Math.round(diffSec / 3600), 'hour');
		return rtf.format(-Math.round(diffSec / 86400), 'day');
	}

	function domainHref(_domain: SiteWatcherDomain): string | null {
		return widget.header_url?.trim() || null;
	}
</script>

<WidgetHeader {widget} title={widget.title ?? 'SiteWatcher'} />
<CardContent class="sitewatcher-card flex min-h-0 flex-col overflow-hidden">
	{#if !configured}
		<p class="text-xs text-muted-foreground">{t('sitewatcher_not_configured', locale)}</p>
	{:else if error && !status}
		<p class="text-xs text-destructive">{error}</p>
	{:else if loading && !status}
		<p class="text-xs text-muted-foreground">{t('sitewatcher_loading', locale)}</p>
	{:else if status}
		<div class="flex h-full min-h-0 flex-col text-xs">
			<div class="shrink-0 space-y-2 pb-2">
				<div class="flex items-start justify-between gap-2">
					<div class="min-w-0">
						<div class="flex items-center gap-1.5 font-medium {summaryTone(status)}">
							<span
								class="inline-block h-2 w-2 shrink-0 rounded-full {stateDot(
									status.down_count > 0
										? 'down'
										: status.attention_count > 0
											? 'attention'
											: 'healthy'
								)}"
							></span>
							<span class="truncate">{summaryLabel(status)}</span>
						</div>
						<div class="mt-0.5 text-muted-foreground">
							{t('sitewatcher_domains_count', locale).replace(
								'{count}',
								String(status.domain_count)
							)}
							{#if status.success_percent != null}
								· {formatPercent(status.success_percent)}
							{/if}
							{#if status.last_checked_at}
								· {formatRelative(status.last_checked_at)}
							{/if}
						</div>
					</div>
					<div
						class="inline-flex shrink-0 rounded-md border border-border/60 bg-secondary/40 p-0.5"
						role="group"
						aria-label={t('sitewatcher_period', locale)}
					>
						{#each PERIODS as period}
							<button
								type="button"
								class="rounded px-1.5 py-0.5 text-[10px] tabular-nums transition-colors {selectedDays ===
								period.days
									? 'bg-background text-foreground shadow-sm'
									: 'text-muted-foreground hover:text-foreground'}"
								aria-pressed={selectedDays === period.days}
								disabled={loading && selectedDays !== period.days}
								onmousedown={(e) => e.stopPropagation()}
								onclick={(e) => void selectPeriod(period.days, e)}
							>
								{period.label}
							</button>
						{/each}
					</div>
				</div>

				{#if error}
					<p class="text-[10px] text-destructive">{error}</p>
				{/if}
			</div>

			{#if !widget.compact && status.domains.length > 0}
				<ul class="min-h-0 flex-1 space-y-2 overflow-y-auto border-t border-border/50 pt-2 pr-0.5">
					{#each status.domains as domain (domain.domain)}
						<li class="space-y-1">
							<div class="flex min-w-0 items-center gap-1.5">
								<span
									class="inline-block h-1.5 w-1.5 shrink-0 rounded-full {stateDot(domain.state)}"
								></span>
								{#if domainHref(domain)}
									<a
										href={domainHref(domain)}
										target="_blank"
										rel="noopener noreferrer"
										class="truncate font-medium hover:underline"
										title={domain.domain}
									>
										{domain.domain}
									</a>
								{:else}
									<span class="truncate font-medium" title={domain.domain}>{domain.domain}</span>
								{/if}
								<span class="ml-auto shrink-0 tabular-nums text-muted-foreground">
									{formatPercent(domain.success_percent)}
								</span>
							</div>
							{#if domain.sparkline.length > 0}
								<div class="flex h-2 items-end gap-0.75" aria-hidden="true">
									{#each domain.sparkline as bar}
										<span
											class="min-w-0.5 flex-1 rounded-xs {sparkClass(bar)}"
											style="height: {bar === 0 ? '35%' : '100%'}"
										></span>
									{/each}
								</div>
							{/if}
							{#if formatLatency(domain.latency_ms) || formatRelative(domain.last_checked_at)}
								<div class="text-[10px] text-muted-foreground">
									{#if formatLatency(domain.latency_ms)}
										{formatLatency(domain.latency_ms)}
									{/if}
									{#if formatLatency(domain.latency_ms) && formatRelative(domain.last_checked_at)}
										·
									{/if}
									{#if formatRelative(domain.last_checked_at)}
										{formatRelative(domain.last_checked_at)}
									{/if}
								</div>
							{/if}
						</li>
					{/each}
				</ul>
			{/if}
		</div>
	{/if}
</CardContent>
