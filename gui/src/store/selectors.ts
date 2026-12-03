import type { AppState, OpenTab } from "./types";

/** Selector: the visible tab, or `null`. */
export function activeTab(state: AppState): OpenTab | null {
  return state.tabs.find((tab) => tab.path === state.activePath) ?? null;
}
