import type { StoreApi } from "zustand";
import { isTauri } from "@tauri-apps/api/core";

import { responseRefSignature } from "../../responseRefs";
import type { AppSettings } from "../../types";
import { activeTab } from "../selectors";
import type { AppState } from "../types";

/**
 * Keep the `<>` output index in sync with the active `.http` tab.
 * A tab switch clears it synchronously and rebuilds immediately for the
 * new `.http` tab; edits to `<>` lines, root-list changes, and output
 * settings changes refresh it after a short debounce. The refresh
 * itself is sequence-guarded, so stale responses are dropped.
 */
export function installResponseRefIndexSubscription(store: StoreApi<AppState>): void {
  function outputSettingsKey(settings: AppSettings | null): string {
    if (!settings) return "";
    const output = settings.response_output;
    return JSON.stringify([output.enabled, output.dir, output.rules]);
  }

  let refIndexTimer: ReturnType<typeof setTimeout> | null = null;
  let refIndexSignature = "";
  let refIndexOutputKey = "";

  function scheduleResponseRefIndex(): void {
    if (refIndexTimer !== null) clearTimeout(refIndexTimer);
    refIndexTimer = setTimeout(() => {
      refIndexTimer = null;
      void store.getState().refreshResponseRefIndex();
    }, 250);
  }

  store.subscribe((state, prev) => {
    if (!isTauri()) return;
    const pathChanged = state.activePath !== prev.activePath;
    const rootsChanged = state.workspaceRoots !== prev.workspaceRoots;
    const settingsChanged = state.settings !== prev.settings;
    if (!pathChanged && !rootsChanged && !settingsChanged && state.tabs === prev.tabs) {
      return;
    }
    const tab = activeTab(state);
    const isHttp = tab?.kind === "http";
    const outputKey = settingsChanged ? outputSettingsKey(state.settings) : refIndexOutputKey;

    if (pathChanged) {
      if (refIndexTimer !== null) {
        clearTimeout(refIndexTimer);
        refIndexTimer = null;
      }
      store.setState({ responseRefIndex: {} });
      refIndexSignature = isHttp && tab ? responseRefSignature(tab.content) : "";
      refIndexOutputKey = outputKey;
      if (isHttp) void store.getState().refreshResponseRefIndex();
      return;
    }

    // Recompute the cheap reference signature only when the active
    // buffer's content changed (not for results/diagnostics patches).
    const contentChanged = tab?.content !== activeTab(prev)?.content;
    const signature =
      isHttp && tab && contentChanged ? responseRefSignature(tab.content) : refIndexSignature;
    const refsChanged = signature !== refIndexSignature;
    const outputChanged = outputKey !== refIndexOutputKey;
    refIndexSignature = signature;
    refIndexOutputKey = outputKey;
    if (isHttp && (refsChanged || rootsChanged || outputChanged)) {
      scheduleResponseRefIndex();
    }
  });
}

/**
 * Reconcile the newly active tab with disk whenever the active file
 * changes. The watcher event is the fast path; this covers missed or
 * coalesced events (e.g. a file edited while the app was in the
 * background) without reading every open tab on each switch.
 */
export function installExternalCheckSubscription(store: StoreApi<AppState>): void {
  store.subscribe((state, prev) => {
    if (!isTauri()) return;
    if (state.activePath === prev.activePath) return;
    const path = state.activePath;
    if (path) void store.getState().checkExternalTab(path);
  });
}
