import type { AppConfig, DashboardTab, WidgetConfig } from './types';

const STORAGE_KEY = 'gopdash-active-tab';

export const tabState = $state({
	activeTabId: null as string | null
});

export function resolveTabs(config: AppConfig | null | undefined): DashboardTab[] {
	return config?.tabs?.filter((t) => t.id?.trim()) ?? [];
}

export function showTabBar(tabs: DashboardTab[]): boolean {
	return tabs.length >= 2;
}

export function defaultTabId(tabs: DashboardTab[]): string | null {
	return tabs[0]?.id ?? null;
}

export function readStoredTabId(tabs: DashboardTab[]): string | null {
	if (tabs.length === 0) return null;
	try {
		const saved = localStorage.getItem(STORAGE_KEY);
		if (saved && tabs.some((t) => t.id === saved)) return saved;
	} catch {
		/* ignore */
	}
	return defaultTabId(tabs);
}

export function storeTabId(tabId: string) {
	try {
		localStorage.setItem(STORAGE_KEY, tabId);
	} catch {
		/* ignore */
	}
}

/** Sync active tab from config (call when config loads/reloads). */
export function syncTabState(config: AppConfig | null | undefined) {
	const tabs = resolveTabs(config);
	if (!showTabBar(tabs)) {
		tabState.activeTabId = null;
		return;
	}
	if (!tabState.activeTabId || !tabs.some((t) => t.id === tabState.activeTabId)) {
		tabState.activeTabId = readStoredTabId(tabs);
	}
}

export function selectTab(tabId: string) {
	if (tabState.activeTabId === tabId) return;
	tabState.activeTabId = tabId;
	storeTabId(tabId);
}

export function widgetsForTab(
	widgets: WidgetConfig[],
	tabs: DashboardTab[],
	activeTabId: string | null
): WidgetConfig[] {
	if (!showTabBar(tabs) || !activeTabId) return widgets;
	const fallback = defaultTabId(tabs);
	return widgets.filter((w) => {
		const tab = w.tab?.trim();
		if (!tab) return activeTabId === fallback;
		return tab === activeTabId;
	});
}

export function localLayoutStorageKey(tabId: string | null): string {
	return tabId ? `gopdash-layout:${tabId}` : 'gopdash-layout';
}
