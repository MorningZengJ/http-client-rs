import { isTauri } from "@tauri-apps/api/core";
import type { StateCreator } from "zustand";

import { api } from "../../api";
import i18n from "../../i18n";
import { notify } from "../../notifications";
import { isPathWithin, normalizePath } from "../../path";
import {
  affectedTabs,
  dirtyTabsUnder,
  mergeDeletedPaths,
  nextRootsAfterRemoval,
  planDelete,
  restoreRoots,
  restoreSaveTargets,
} from "../../deleteTransaction";
import { pathsTouchedBy } from "../../workspaceSelection";
import { workspaceBridge } from "../../workspaceBridge";
import { rememberActiveEnv } from "../envByFile";
import { activeTab } from "../selectors";
import { clearRecentlyDeleted, isAutoSaveBlocked, markRecentlyDeleted, runtime } from "../runtime";
import type { AppState } from "../types";
import type { DeleteOutcome, RedoOutcome, UndoOutcome, WorkspaceNode } from "../../types";

export interface WorkspaceSlice {
  /** Mounted workspace folders (absolute paths). */
  workspaceRoots: string[];
  /** Scanned tree for `workspaceRoots`. */
  workspace: WorkspaceNode[];
  /**
   * `<>` filename → absolute path in the configured output directories,
   * for the active `.http` tab. Cleared on a tab switch and rebuilt when
   * the active tab, its `<>` lines, the workspace roots, or the output
   * settings change. In-memory only.
   */
  responseRefIndex: Record<string, string>;
  addFolder: () => Promise<void>;
  removeFolder: (path: string) => Promise<void>;
  rescanWorkspace: () => Promise<void>;
  refreshResponseRefIndex: () => Promise<void>;
  scheduleWorkspaceRefresh: () => void;
  deleteWorkspacePaths: (paths: string[]) => Promise<DeleteOutcome>;
  undoWorkspaceDelete: () => Promise<UndoOutcome | null>;
  redoWorkspaceDelete: () => Promise<RedoOutcome | null>;
}

/**
 * Helpers owned by the composition root and shared with the actions that
 * stay there (session restore, new-file flows): they are injected rather
 * than duplicated.
 */
export interface WorkspaceDeps {
  applyRoots: (roots: string[]) => void;
  rescan: (options?: { silent?: boolean }) => Promise<void>;
  cancelIdleSave: (path: string) => void;
  persistTabs: () => void;
  scheduleIdleSave: (path: string) => void;
}

type WorkspaceInitializer = StateCreator<AppState, [], [], WorkspaceSlice>;
type WorkspaceSet = Parameters<WorkspaceInitializer>[0];
type WorkspaceGet = Parameters<WorkspaceInitializer>[1];

/**
 * Mounted folders, the scanned tree, and the workspace delete/undo/redo
 * transaction. Tab teardown happens through injected tab helpers because
 * the tab slice owns its own state.
 */
export function createWorkspaceSlice(
  set: WorkspaceSet,
  get: WorkspaceGet,
  deps: WorkspaceDeps,
): WorkspaceSlice {
  let responseIndexSeq = 0;

  /** Wait for any write already running under `prefixes`. */
  async function awaitAffectedSaves(prefixes: string[]): Promise<void> {
    const pending = [...runtime.inFlightSaves.entries()]
      .filter(([path]) => pathsTouchedBy([path], prefixes).length > 0)
      .map(([, promise]) => promise);
    if (pending.length > 0) await Promise.allSettled(pending);
  }

  /**
   * Drop every tab under `prefixes` without prompting. The delete
   * confirmation already warned about unsaved edits.
   */
  function forceCloseTabsUnder(prefixes: string[]): void {
    if (prefixes.length === 0) return;
    const affected = (path: string) => prefixes.some((prefix) => isPathWithin(path, prefix));
    const oldTabs = get().tabs;
    const remaining = oldTabs.filter((tab) => !affected(tab.path));
    if (remaining.length === oldTabs.length) return;

    for (const tab of oldTabs) {
      if (!affected(tab.path)) continue;
      deps.cancelIdleSave(tab.path);
      runtime.pendingIdleSave.delete(tab.path);
      runtime.pendingRefresh.delete(tab.path);
      runtime.missingNotified.delete(normalizePath(tab.path));
      rememberActiveEnv(tab.path, null);
    }

    const reveal = get().pendingReveal;
    const fold = get().pendingFold;
    let activePath = get().activePath;
    if (activePath && affected(activePath)) {
      const closedIndex = oldTabs.findIndex((tab) => tab.path === activePath);
      activePath = remaining[Math.min(closedIndex, remaining.length - 1)]?.path ?? null;
    }
    set({
      tabs: remaining,
      activePath,
      pendingReveal: reveal && affected(reveal.path) ? null : reveal,
      pendingFold: fold && affected(fold.path) ? null : fold,
      conflicts: get().conflicts.filter((conflict) => !affected(conflict.path)),
    });
    deps.persistTabs();
    // Drop the deleted files from the editor layout (imperative close,
    // no dirty prompt: the files are already gone from disk).
    for (const tab of oldTabs) {
      if (affected(tab.path)) {
        workspaceBridge.closeTab(tab.path);
      }
    }
  }

  function notifyDeletion(outcome: DeleteOutcome): void {
    const count = outcome.deleted.length;
    if (count > 0) {
      const undoable = outcome.deleted.every((entry) => entry.undo_available);
      notify({
        level: "success",
        title: i18n.t("workspace.movedToTrash", { count }),
        detail: undoable ? i18n.t("workspace.undoHint") : i18n.t("workspace.undoUnavailable"),
        source: i18n.t("source.workspace"),
      });
    }
    if (outcome.failed.length > 0) {
      notify({
        level: "warning",
        title: i18n.t("workspace.couldNotDelete", {
          count: outcome.failed.length,
        }),
        detail: i18n.t("workspace.deleteFailedDetail", {
          path: outcome.failed[0].path,
          error: outcome.failed[0].error,
        }),
        source: i18n.t("source.workspace"),
      });
    }
  }

  return {
    workspaceRoots: [],
    workspace: [],
    responseRefIndex: {},

    async addFolder() {
      try {
        const roots = await api.pickWorkspaceRoot(i18n.t("store.addFolderDialogTitle"));
        if (!roots) return;
        deps.applyRoots(roots);
        await deps.rescan();
      } catch (error) {
        notify({
          level: "error",
          title: i18n.t("store.addFolderFailedTitle"),
          detail: String(error),
          source: i18n.t("source.workspace"),
        });
      }
    },

    async removeFolder(path) {
      try {
        const roots = await api.removeWorkspaceRoot(path);
        deps.applyRoots(roots);
        await deps.rescan();
      } catch (error) {
        notify({
          level: "error",
          title: i18n.t("store.removeFolderFailedTitle"),
          detail: String(error),
          source: i18n.t("source.workspace"),
        });
      }
    },

    rescanWorkspace: deps.rescan,

    async refreshResponseRefIndex() {
      const seq = ++responseIndexSeq;
      const tab = activeTab(get());
      if (!isTauri() || !tab || tab.kind !== "http") {
        set({ responseRefIndex: {} });
        return;
      }
      const roots = [...get().workspaceRoots];
      try {
        const index = await api.indexResponseRefs(tab.path, tab.content, roots);
        if (seq !== responseIndexSeq) return;
        const current = activeTab(get());
        if (!current || current.path !== tab.path) return;
        set({ responseRefIndex: index });
      } catch (error) {
        // The jump resolver searches the directories itself, so a failed
        // index is only a missed optimization — never a user-facing error.
        if (seq === responseIndexSeq) {
          console.warn("response reference index failed", error);
        }
      }
    },

    /** Coalesce watcher/focus events into one silent rescan. */
    scheduleWorkspaceRefresh() {
      if (runtime.workspaceRefreshTimer) return;
      runtime.workspaceRefreshTimer = setTimeout(() => {
        runtime.workspaceRefreshTimer = null;
        void deps.rescan({ silent: true });
      }, 200);
    },

    async deleteWorkspacePaths(rawPaths) {
      const paths = planDelete(rawPaths);
      if (paths.length === 0) {
        throw new Error(i18n.t("workspace.nothingToDelete"));
      }
      const roots = [...get().workspaceRoots];
      const touchedTabs = affectedTabs(get().tabs, paths);
      const previousBlocked = runtime.autoSaveBlocked;
      // Bar both scheduled and already-running autosaves until the
      // trash operation finishes: save_file creates missing files.
      runtime.autoSaveBlocked = [...previousBlocked, ...paths];
      // Close the in-flight `openPath` window before the IPC round-trip;
      // failed paths are released again below.
      markRecentlyDeleted(paths);
      for (const path of touchedTabs) deps.cancelIdleSave(path);
      try {
        await awaitAffectedSaves(paths);
        const outcome = await api.deletePaths(paths, roots);
        const deletedPaths = outcome.deleted.map((entry) => entry.path);
        clearRecentlyDeleted(mergeDeletedPaths(paths, deletedPaths));
        if (deletedPaths.length > 0) {
          forceCloseTabsUnder(deletedPaths);
          const remainingRoots = nextRootsAfterRemoval(get().workspaceRoots, outcome.removed_roots);
          if (remainingRoots.length !== get().workspaceRoots.length) {
            deps.applyRoots(remainingRoots);
          }
          runtime.lastUndoRestored = [];
          await deps.rescan({ silent: true });
          notifyDeletion(outcome);
        } else if (outcome.failed.length > 0) {
          notify({
            level: "error",
            title: i18n.t("workspace.deleteFailedTitle"),
            detail: i18n.t("workspace.deleteFailedDetail", {
              path: outcome.failed[0].path,
              error: outcome.failed[0].error,
            }),
            source: i18n.t("source.workspace"),
          });
        }
        return outcome;
      } catch (error) {
        clearRecentlyDeleted(paths);
        throw error;
      } finally {
        runtime.autoSaveBlocked = previousBlocked;
        for (const path of restoreSaveTargets(get().tabs, paths, isAutoSaveBlocked)) {
          deps.scheduleIdleSave(path);
        }
      }
    },

    async undoWorkspaceDelete() {
      try {
        const outcome = await api.undoDelete();
        if (!outcome) return null;
        clearRecentlyDeleted(outcome.restored);
        if (outcome.restored_roots.length > 0) {
          deps.applyRoots(restoreRoots(get().workspaceRoots, outcome.restored_roots));
        }
        runtime.lastUndoRestored = outcome.restored;
        await deps.rescan({ silent: true });
        const count = outcome.restored.length;
        if (count > 0) {
          notify({
            level: "success",
            title: i18n.t("workspace.restored", { count }),
            detail: i18n.t("workspace.redoHint"),
            source: i18n.t("source.workspace"),
          });
        }
        if (outcome.failed.length > 0) {
          notify({
            level: "warning",
            title: i18n.t("workspace.couldNotRestore", {
              count: outcome.failed.length,
            }),
            detail: i18n.t("workspace.deleteFailedDetail", {
              path: outcome.failed[0].path,
              error: outcome.failed[0].error,
            }),
            source: i18n.t("source.workspace"),
          });
        }
        return outcome;
      } catch (error) {
        notify({
          level: "error",
          title: i18n.t("workspace.undoFailedTitle"),
          detail: String(error),
          source: i18n.t("source.workspace"),
        });
        return null;
      }
    },

    async redoWorkspaceDelete() {
      const prefixes = [...runtime.lastUndoRestored];
      const dirtyPaths = dirtyTabsUnder(get().tabs, prefixes);
      if (dirtyPaths.length > 0) {
        // Re-tashing now would silently drop edits made after the undo.
        const name =
          get().tabs.find((tab) => dirtyPaths.includes(tab.path))?.fileName ?? dirtyPaths[0];
        notify({
          level: "warning",
          title: i18n.t("workspace.redoCanceledTitle"),
          detail: i18n.t("workspace.redoCanceledDetail", { name }),
          source: i18n.t("source.workspace"),
        });
        return null;
      }
      const previousBlocked = runtime.autoSaveBlocked;
      runtime.autoSaveBlocked = [...previousBlocked, ...prefixes];
      markRecentlyDeleted(prefixes);
      for (const path of affectedTabs(get().tabs, prefixes)) deps.cancelIdleSave(path);
      try {
        await awaitAffectedSaves(prefixes);
        const outcome = await api.redoDelete(get().workspaceRoots);
        if (!outcome) {
          clearRecentlyDeleted(prefixes);
          return null;
        }
        const deletedPaths = outcome.deleted.map((entry) => entry.path);
        clearRecentlyDeleted(mergeDeletedPaths(prefixes, deletedPaths));
        if (deletedPaths.length > 0) {
          forceCloseTabsUnder(deletedPaths);
          const remainingRoots = nextRootsAfterRemoval(get().workspaceRoots, outcome.removed_roots);
          if (remainingRoots.length !== get().workspaceRoots.length) {
            deps.applyRoots(remainingRoots);
          }
          runtime.lastUndoRestored = [];
          await deps.rescan({ silent: true });
          notifyDeletion(outcome);
        } else if (outcome.failed.length > 0) {
          notify({
            level: "error",
            title: i18n.t("workspace.redoFailedTitle"),
            detail: i18n.t("workspace.deleteFailedDetail", {
              path: outcome.failed[0].path,
              error: outcome.failed[0].error,
            }),
            source: i18n.t("source.workspace"),
          });
        }
        return outcome;
      } catch (error) {
        clearRecentlyDeleted(prefixes);
        notify({
          level: "error",
          title: i18n.t("workspace.redoFailedTitle"),
          detail: String(error),
          source: i18n.t("source.workspace"),
        });
        return null;
      } finally {
        runtime.autoSaveBlocked = previousBlocked;
        for (const path of restoreSaveTargets(get().tabs, prefixes, isAutoSaveBlocked)) {
          deps.scheduleIdleSave(path);
        }
      }
    },
  };
}
