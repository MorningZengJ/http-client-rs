import type { AppState, OpenTab } from "./types";

/** Selector: the visible tab, or `null`. */
export function activeTab(state: AppState): OpenTab | null {
  return state.tabs.find((tab) => tab.path === state.activePath) ?? null;
}

/**
 * Everything an open tab exposes except its editor buffer. Chrome that
 * only renders metadata (toolbar, request rail, status bar, tab strip)
 * subscribes to this projection through `useShallow`: typing replaces the
 * whole tab object on every keystroke, but every field here keeps its
 * identity, so those components do not re-render.
 */
export interface TabMeta {
  path: string;
  fileName: string;
  kind: OpenTab["kind"];
  dirty: boolean;
  requests: OpenTab["requests"];
  selectedIndex: number | null;
  environments: string[];
  activeEnv: string | null;
}

/** Project one tab onto its metadata (buffer excluded). */
export function tabMeta(tab: OpenTab | null): TabMeta | null {
  if (!tab) return null;
  return {
    path: tab.path,
    fileName: tab.fileName,
    kind: tab.kind,
    dirty: tab.dirty,
    requests: tab.requests,
    selectedIndex: tab.selectedIndex,
    environments: tab.environments,
    activeEnv: tab.activeEnv,
  };
}

/** Metadata for one tab by path; `null` when the tab is not open. */
export function tabMetaAt(tabs: OpenTab[], path: string): TabMeta | null {
  return tabMeta(tabs.find((tab) => tab.path === path) ?? null);
}

/** Metadata of the active tab; pair with `useShallow` in components. */
export function activeTabMeta(state: AppState): TabMeta | null {
  return tabMeta(activeTab(state));
}

/**
 * Buffer of the active tab; `null` when no tab is open. Subscribers
 * re-render on every edit by design (status bar size readout).
 */
export function activeContent(state: AppState): string | null {
  return activeTab(state)?.content ?? null;
}
