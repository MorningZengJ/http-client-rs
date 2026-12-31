import type { StateCreator } from "zustand";

import { api } from "../../api";
import { bumpDebug } from "../../debug";
import { classifyExternalChange } from "../../externalChange";
import { isEnvPath, isHeadersPath } from "../../editor/fileLanguage";
import { analyzeMerge, mergeTooLarge } from "../../editor/merge";
import { chooseActiveEnv } from "../../envSelection";
import i18n from "../../i18n";
import { notify } from "../../notifications";
import { basename, isPathWithin, normalizePath, samePath } from "../../path";
import {
  gateSaveTab,
  isSavedResult,
  mergedTabPatch,
  savedTabPatch,
  type SaveResult,
} from "../../saveDecision";
import { rememberActiveEnv } from "../envByFile";
import { isRecentlyDeleted, runtime } from "../runtime";
import type { AppState, FileConflict, MergeApplyResult, OpenTab } from "../types";

export interface ConflictsSlice {
  /**
   * Files that changed on disk while their buffer had unsaved edits.
   * The dialog shows the head; resolving it reveals the next one.
   */
  conflicts: FileConflict[];
  /** Watcher `file-changed`: inspect only tabs under these paths. */
  handleFileChanges: (paths: string[]) => void;
  /** Inspect one open tab against disk (focus/tab-activation fallback). */
  checkExternalTab: (path: string) => Promise<void>;
  /** Focus fallback: inspect every open tab against disk. */
  checkExternalTabs: () => void;
  /** Save every dirty tab (window blur / before a run). */
  saveAllDirty: () => Promise<boolean>;
  /** Flush before closing the window; `false` keeps it open. */
  flushBeforeClose: () => Promise<boolean>;
  /** Take the disk version, discarding the buffer. */
  resolveConflictReload: (path: string) => Promise<void>;
  /** Keep the buffer; the next save may overwrite the observed disk version. */
  resolveConflictKeep: (path: string) => void;
  /** Close the tab without saving. */
  resolveConflictClose: (path: string) => void;
  /** Apply a (smart or manual) merge result and write it to disk. */
  applyMergedContent: (path: string, merged: string) => Promise<MergeApplyResult>;
}

/** Helpers owned by the composition root, injected to avoid duplication. */
export interface ConflictsDeps {
  tabByPath: (path: string) => OpenTab | undefined;
  patchTab: (path: string, patch: Partial<OpenTab>) => void;
  cancelIdleSave: (path: string) => void;
  scheduleIdleSave: (path: string) => void;
  scheduleRefresh: (path: string | null) => void;
  refreshHttpEnvironments: () => Promise<void>;
  scheduleEnvRefresh: () => void;
  scheduleHeadersRefresh: () => void;
  removeTab: (path: string) => void;
  isSaveBlocked: (path: string) => boolean;
}

/** Saved-tab write serialization exposed to the other slices. */
export interface ConflictsRuntime {
  slice: ConflictsSlice;
  saveTab: (path: string) => Promise<SaveResult>;
}

type ConflictsInitializer = StateCreator<AppState, [], [], ConflictsSlice>;
type ConflictsSet = Parameters<ConflictsInitializer>[0];
type ConflictsGet = Parameters<ConflictsInitializer>[1];

/**
 * External-change detection, the conflict queue, the save gate, and the
 * merge write path. `saveTab` is returned separately because the tab and
 * run slices save through it but it is not part of the public store API.
 */
export function createConflictsSlice(
  set: ConflictsSet,
  get: ConflictsGet,
  deps: ConflictsDeps,
): ConflictsRuntime {
  /** Precompute the smart-merge option for a conflict prompt. */
  function conflictMergeInfo(
    tab: OpenTab,
    disk: string | null,
  ): Pick<FileConflict, "merged" | "mergeUnavailable"> {
    if (disk === null || mergeTooLarge(tab.mergeBase, tab.content, disk)) {
      return { merged: null, mergeUnavailable: true };
    }
    const analysis = analyzeMerge(tab.mergeBase, tab.content, disk);
    return { merged: analysis.merged, mergeUnavailable: false };
  }

  /** Queue (or update) a conflict prompt for `path`. */
  function enqueueConflict(path: string, disk: string | null): void {
    const tab = deps.tabByPath(path);
    if (!tab) return;
    deps.cancelIdleSave(path);
    const info = conflictMergeInfo(tab, disk);
    const existing = get().conflicts.find((conflict) => samePath(conflict.path, path));
    if (existing) {
      set({
        conflicts: get().conflicts.map((conflict) =>
          conflict === existing
            ? {
                ...conflict,
                diskContent: disk,
                bufferContent: tab.content,
                baseContent: tab.mergeBase,
                ...info,
              }
            : conflict,
        ),
      });
      return;
    }
    set({
      conflicts: [
        ...get().conflicts,
        {
          path: tab.path,
          fileName: tab.fileName,
          diskContent: disk,
          bufferContent: tab.content,
          baseContent: tab.mergeBase,
          ...info,
        },
      ],
    });
  }

  function updateConflict(path: string, patch: Partial<FileConflict>): void {
    set({
      conflicts: get().conflicts.map((conflict) =>
        samePath(conflict.path, path) ? { ...conflict, ...patch } : conflict,
      ),
    });
  }

  function removeConflict(path: string): void {
    const next = get().conflicts.filter((conflict) => !samePath(conflict.path, path));
    if (next.length !== get().conflicts.length) set({ conflicts: next });
  }

  /** External deletion: a dirty tab asks how to proceed; a clean one
   *  stays open with a single warning (saving later recreates it). */
  function handleMissing(path: string): void {
    const tab = deps.tabByPath(path);
    if (!tab) return;
    if (tab.dirty) {
      enqueueConflict(path, null);
      return;
    }
    deps.patchTab(path, { lastDiskContent: null });
    const key = normalizePath(path);
    if (runtime.missingNotified.has(key)) return;
    runtime.missingNotified.add(key);
    notify({
      level: "warning",
      title: i18n.t("store.fileDeletedTitle"),
      detail: tab.fileName,
      source: i18n.t("source.file"),
    });
  }

  /**
   * Replace a tab's buffer with the disk version and refresh the
   * `.http`/env metadata. Used for silent reloads and "reload" in the
   * conflict dialog; the buffer is only touched when it still matches
   * the caller's snapshot (or the caller passes a fresh disk value).
   */
  async function applyDiskContent(path: string, disk: string): Promise<void> {
    // Block blur/idle saves while the buffer and metadata are replaced;
    // otherwise a concurrent save could see a half-applied state.
    const key = normalizePath(path);
    runtime.diskBusyPaths.add(key);
    try {
      await applyDiskContentInner(path, disk);
    } finally {
      runtime.diskBusyPaths.delete(key);
    }
  }

  async function applyDiskContentInner(path: string, disk: string): Promise<void> {
    const tab = deps.tabByPath(path);
    if (!tab) return;
    let actual = disk;
    let requests = tab.requests;
    let environments = tab.environments;
    let activeEnv = tab.activeEnv;
    if (tab.kind === "http" || tab.kind === "env") {
      try {
        const opened = await api.openFile(path);
        const current = deps.tabByPath(path);
        if (!current) return;
        // The file may have changed again between read_file and open_file.
        actual = opened.content;
        if (tab.kind === "http") requests = opened.requests;
        environments = opened.environments;
        activeEnv = chooseActiveEnv({
          currentActiveEnv: current.activeEnv,
          availableEnvironments: opened.environments,
          fallbackEnvironment: opened.active_environment,
        });
        rememberActiveEnv(path, activeEnv);
      } catch (error) {
        // Metadata refresh failed; a content-only reload is still useful.
        console.warn("could not refresh file metadata", error);
      }
    }
    const current = deps.tabByPath(path);
    if (!current) return;
    const selectedIndex =
      current.kind === "http"
        ? requests.length === 0
          ? null
          : current.selectedIndex !== null && current.selectedIndex < requests.length
            ? current.selectedIndex
            : 0
        : current.selectedIndex;
    deps.patchTab(path, {
      content: actual,
      dirty: false,
      mergeBase: actual,
      lastDiskContent: actual,
      requests: current.kind === "http" ? requests : current.requests,
      environments,
      activeEnv,
      diagnostics: [],
      selectedIndex,
    });
    bumpDebug("externalReloads");
    runtime.missingNotified.delete(normalizePath(path));
    deps.scheduleRefresh(path);
    if (current.kind === "env") await deps.refreshHttpEnvironments();
    if (current.kind === "headers") deps.scheduleHeadersRefresh();
  }

  /** One disk check for one tab; classification is in externalChange.ts. */
  async function checkExternalTabOnce(path: string): Promise<void> {
    if (isRecentlyDeleted(path)) return;
    const tab = deps.tabByPath(path);
    if (!tab) return;
    if (deps.isSaveBlocked(path)) return;
    // A save may be writing this path; its promise updates the snapshot
    // before resolving, so waiting avoids reading a stale/partial file.
    const pending = runtime.inFlightSaves.get(path);
    if (pending) await pending.catch(() => undefined);
    if (!deps.tabByPath(path)) return;
    if (deps.isSaveBlocked(path)) return;

    let disk: string | null;
    try {
      disk = await api.readFile(path);
    } catch (error) {
      // Transient (network share, lock): retry on the next event/focus.
      console.warn("external change check failed", error);
      return;
    }
    const current = deps.tabByPath(path);
    if (!current) return;
    if (deps.isSaveBlocked(path)) return;
    if (disk !== null) runtime.missingNotified.delete(normalizePath(path));

    switch (classifyExternalChange(current, disk)) {
      case "ignore":
        return;
      case "missing":
        handleMissing(path);
        return;
      case "adopt":
        deps.patchTab(path, {
          dirty: false,
          mergeBase: disk as string,
          lastDiskContent: disk,
        });
        return;
      case "silent":
        await applyDiskContent(path, disk as string);
        return;
      case "conflict":
        enqueueConflict(path, disk);
        return;
    }
  }

  /** Path-level single-flight: events during a check trigger one rerun. */
  async function checkExternalTab(path: string): Promise<void> {
    if (runtime.externalChecksBusy.has(path)) {
      runtime.externalRecheck.add(path);
      return;
    }
    runtime.externalChecksBusy.add(path);
    try {
      do {
        runtime.externalRecheck.delete(path);
        await checkExternalTabOnce(path);
      } while (runtime.externalRecheck.has(path));
    } finally {
      runtime.externalChecksBusy.delete(path);
    }
  }

  /** Check every open tab (focus fallback / shape-change events). */
  function checkExternalTabs(): void {
    for (const tab of get().tabs) void checkExternalTab(tab.path);
  }

  /** Save every dirty tab; true only when all attempts succeeded. */
  async function saveAllDirty(): Promise<boolean> {
    let ok = true;
    for (const tab of [...get().tabs]) {
      if (!tab.dirty) continue;
      const result = await saveTab(tab.path);
      if (result === "closed") continue; // tab went away mid-flush
      if (!isSavedResult(result)) ok = false;
    }
    return ok;
  }

  /** Flush before the window closes. Any conflict/failure keeps it open. */
  async function flushBeforeClose(): Promise<boolean> {
    if (runtime.closingFlush) return runtime.closingFlush;
    const run = (async () => {
      for (let attempt = 0; attempt < 3; attempt++) {
        if (!get().tabs.some((tab) => tab.dirty)) break;
        if (!(await saveAllDirty())) return false;
      }
      return get().conflicts.length === 0 && !get().tabs.some((tab) => tab.dirty);
    })();
    runtime.closingFlush = run;
    try {
      return await run;
    } finally {
      if (runtime.closingFlush === run) runtime.closingFlush = null;
    }
  }

  async function reloadConflict(path: string): Promise<void> {
    const conflict = get().conflicts.find((entry) => samePath(entry.path, path));
    const tab = deps.tabByPath(path);
    if (!conflict) return;
    if (!tab) {
      removeConflict(path);
      return;
    }
    if (conflict.diskContent === null) {
      removeConflict(path);
      return;
    }
    // Never discard edits typed after the prompt was captured.
    if (tab.content !== conflict.bufferContent) {
      updateConflict(path, {
        bufferContent: tab.content,
        baseContent: tab.mergeBase,
        ...conflictMergeInfo(tab, conflict.diskContent),
      });
      return;
    }
    await applyDiskContent(path, conflict.diskContent);
    removeConflict(path);
    // The disk may have changed again while the prompt was open; the
    // watcher event for it was skipped because of the pending conflict.
    void checkExternalTab(path);
  }

  function keepConflict(path: string): void {
    const conflict = get().conflicts.find((entry) => samePath(entry.path, path));
    if (!conflict) return;
    // Accept the observed disk version as the save expectation: the next
    // protected save may deliberately overwrite it with the buffer.
    deps.patchTab(path, { lastDiskContent: conflict.diskContent });
    removeConflict(path);
    deps.scheduleIdleSave(path);
    void checkExternalTab(path);
  }

  function closeConflict(path: string): void {
    removeConflict(path);
    deps.removeTab(path);
  }

  async function applyMerged(path: string, merged: string): Promise<MergeApplyResult> {
    const conflict = get().conflicts.find((entry) => samePath(entry.path, path));
    const tab = deps.tabByPath(path);
    if (!conflict || !tab) return "missing";
    if (tab.content !== conflict.bufferContent) {
      updateConflict(path, {
        bufferContent: tab.content,
        baseContent: tab.mergeBase,
        ...conflictMergeInfo(tab, conflict.diskContent),
      });
      return "buffer-changed";
    }
    // Block blur/idle saves and disk checks while the merge is written.
    const key = normalizePath(path);
    runtime.diskBusyPaths.add(key);
    try {
      return await writeMerged(path, merged, conflict);
    } finally {
      runtime.diskBusyPaths.delete(key);
    }
  }

  async function writeMerged(
    path: string,
    merged: string,
    conflict: FileConflict,
  ): Promise<MergeApplyResult> {
    deps.cancelIdleSave(path);
    deps.patchTab(path, { content: merged, dirty: true });
    deps.scheduleRefresh(path);
    try {
      const outcome = await api.saveFile(path, merged, conflict.diskContent);
      if (outcome.status === "conflict") {
        const current = deps.tabByPath(path);
        if (current) {
          updateConflict(path, {
            diskContent: outcome.disk_content,
            bufferContent: current.content,
            ...conflictMergeInfo(current, outcome.disk_content),
          });
        }
        return "disk-changed";
      }
      const current = deps.tabByPath(path);
      if (current) {
        deps.patchTab(path, mergedTabPatch(merged));
        if (current.kind === "headers") deps.scheduleHeadersRefresh();
      }
      runtime.missingNotified.delete(normalizePath(path));
      removeConflict(path);
      void checkExternalTab(path);
      return "applied";
    } catch (error) {
      notify({
        level: "error",
        title: i18n.t("store.saveFailedTitle"),
        detail: `${basename(path)} — ${String(error)}`,
        source: i18n.t("source.save"),
      });
      // Keep the merged buffer; the user can save it again explicitly.
      removeConflict(path);
      return "failed";
    }
  }

  /** Track the newest in-flight write per path so deletion can wait for
   *  it before moving the file to the Recycle Bin. Saves on the same path
   *  are serialized so a focus-loss flush cannot race an explicit Ctrl+S
   *  past the version check. */
  function saveTab(path: string): Promise<SaveResult> {
    const previous = runtime.inFlightSaves.get(path);
    const run = (previous ?? Promise.resolve<SaveResult>("clean")).then(() => saveTabInner(path));
    runtime.inFlightSaves.set(path, run);
    void run.finally(() => {
      if (runtime.inFlightSaves.get(path) === run) runtime.inFlightSaves.delete(path);
    });
    return run;
  }

  async function saveTabInner(path: string): Promise<SaveResult> {
    deps.cancelIdleSave(path);
    const tab = deps.tabByPath(path);
    if (!tab) return "closed";
    const gate = gateSaveTab(tab, deps.isSaveBlocked(path));
    if (gate !== "ready") return gate;
    const written = tab.content;
    const expected = tab.lastDiskContent;
    try {
      const outcome = await api.saveFile(path, written, expected);
      if (outcome.status === "conflict") {
        const current = deps.tabByPath(path);
        if (!current) return "closed";
        enqueueConflict(path, outcome.disk_content);
        return "conflict";
      }
      const current = deps.tabByPath(path);
      if (!current) return "closed";
      deps.patchTab(path, savedTabPatch(current, written));
      if (tab.kind === "env") await deps.refreshHttpEnvironments();
      if (tab.kind === "headers") deps.scheduleHeadersRefresh();
      return "saved";
    } catch (error) {
      notify({
        level: "error",
        title: i18n.t("store.saveFailedTitle"),
        detail: `${basename(path)} — ${String(error)}`,
        source: i18n.t("source.save"),
      });
      return "failed";
    }
  }

  return {
    saveTab,
    slice: {
      conflicts: [],

      handleFileChanges(paths) {
        const tabs = get().tabs;
        const checks = new Set<string>();
        for (const changed of paths) {
          // Header-rule files affect every `.http` tab below them, even
          // when the event is the delete/move that `isRecentlyDeleted`
          // would otherwise skip.
          if (isHeadersPath(changed)) deps.scheduleHeadersRefresh();
          if (isRecentlyDeleted(changed)) continue;
          for (const tab of tabs) {
            // A directory removal/rename event also affects tabs below it.
            if (samePath(tab.path, changed) || isPathWithin(tab.path, changed)) {
              checks.add(tab.path);
            }
          }
          if (isEnvPath(changed)) deps.scheduleEnvRefresh();
        }
        for (const path of checks) void checkExternalTab(path);
      },

      checkExternalTab(path) {
        return checkExternalTab(path);
      },

      checkExternalTabs() {
        checkExternalTabs();
      },

      saveAllDirty() {
        return saveAllDirty();
      },

      flushBeforeClose() {
        return flushBeforeClose();
      },

      async resolveConflictReload(path) {
        await reloadConflict(path);
      },

      resolveConflictKeep(path) {
        keepConflict(path);
      },

      resolveConflictClose(path) {
        closeConflict(path);
      },

      applyMergedContent(path, merged) {
        return applyMerged(path, merged);
      },
    },
  };
}
