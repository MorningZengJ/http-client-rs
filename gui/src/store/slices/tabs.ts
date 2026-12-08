import type { StateCreator } from "zustand";
import { message } from "@tauri-apps/plugin-dialog";

import { api } from "../../api";
import { disposeModel } from "../../editor/modelBridge";
import { kindForPath } from "../../editor/fileLanguage";
import i18n from "../../i18n";
import { notify } from "../../notifications";
import { basename, normalizePath } from "../../path";
import { isSavedResult, type SaveResult } from "../../saveDecision";
import { workspaceBridge } from "../../workspaceBridge";
import { rememberedEnv } from "../envByFile";
import { isRecentlyDeleted, runtime } from "../runtime";
import type { AppState, OpenTab } from "../types";

export interface TabsSlice {
  /** Open tabs in creation order. */
  tabs: OpenTab[];
  /** Path of the visible tab; `null` when no tab is open. */
  activePath: string | null;
  /** Latest "select this file in the workspace tree" request. */
  treeSelectRequest: { path: string; seq: number } | null;
  selectInTree: (path: string) => void;
  openPath: (path: string) => Promise<void>;
  activateTab: (path: string) => void;
  closeTab: (path: string) => Promise<void>;
}

/**
 * Tab helpers owned by the composition root: they are shared by the
 * remaining actions (save, conflict, workspace) that still live in
 * `store.ts`, so they are injected rather than duplicated here.
 */
export interface TabsDeps {
  tabByPath: (path: string) => OpenTab | undefined;
  persistTabs: () => void;
  scheduleRefresh: (path: string | null) => void;
  scheduleIdleSave: (path: string) => void;
  cancelIdleSave: (path: string) => void;
  saveTab: (path: string) => Promise<SaveResult>;
  removeTab: (path: string) => void;
}

type TabsInitializer = StateCreator<AppState, [], [], TabsSlice>;

/** Open-tab state plus the open/activate/close lifecycle. */
export function createTabsSlice(
  set: Parameters<TabsInitializer>[0],
  get: Parameters<TabsInitializer>[1],
  deps: TabsDeps,
): TabsSlice {
  return {
    tabs: [],
    activePath: null,
    treeSelectRequest: null,

    selectInTree(path) {
      set({
        treeSelectRequest: {
          path,
          seq: (get().treeSelectRequest?.seq ?? 0) + 1,
        },
      });
    },

    async openPath(path) {
      const existing = deps.tabByPath(path);
      if (existing) {
        get().activateTab(path);
        return;
      }
      // Double-click (or two rapid activations) can re-enter before the
      // first `openFile` resolves; without this guard both calls pass
      // the existence check above and append the same file twice.
      if (runtime.openingPaths.has(path)) return;
      runtime.openingPaths.add(path);
      try {
        const opened = await api.openFile(path);
        // The file was moved to the Recycle Bin while the read was in
        // flight — do not resurrect it as a tab.
        if (isRecentlyDeleted(opened.path)) return;
        // A previously closed tab may have left a stale Monaco model
        // (discarded edits, on-disk changes) — drop it so the fresh
        // buffer from disk wins and undo cannot resurrect old content.
        // No-op until the lazy editor chunk has loaded (no model exists
        // before that).
        disposeModel(opened.path);

        const kind = kindForPath(opened.path);
        // Remembered per-file choice wins over the backend auto-select;
        // a stale name (env removed from the file) falls back to it.
        const remembered =
          kind === "http" || kind === "env" ? rememberedEnv(opened.path) : undefined;
        const tab: OpenTab = {
          path: opened.path,
          fileName: basename(opened.path),
          kind,
          content: opened.content,
          dirty: false,
          mergeBase: opened.content,
          lastDiskContent: opened.content,
          requests: kind === "http" ? opened.requests : [],
          selectedIndex: kind === "http" && opened.requests.length > 0 ? 0 : null,
          environments: kind === "http" || kind === "env" ? opened.environments : [],
          activeEnv:
            kind === "http" || kind === "env"
              ? remembered && opened.environments.includes(remembered)
                ? remembered
                : opened.active_environment
              : null,
          diagnostics: [],
          inheritedHeaders: [],
          results: [],
        };
        set({
          tabs: [...get().tabs, tab],
          activePath: tab.path,
          // A newly opened file is what the user is looking at now;
          // Settings stays in the strip but gives up the surface.
          settingsActive: false,
        });
        runtime.missingNotified.delete(normalizePath(opened.path));
        deps.persistTabs();
        // The file joins the focused editor window (the workspace
        // selects the new tab).
        workspaceBridge.addTab(tab.path, tab.fileName);
        deps.scheduleRefresh(tab.path);
      } catch (error) {
        notify({
          level: "error",
          title: i18n.t("store.openFailedTitle"),
          detail: `${basename(path)} — ${String(error)}`,
          source: i18n.t("source.open"),
        });
      } finally {
        runtime.openingPaths.delete(path);
      }
    },

    activateTab(path) {
      // Clicking the already-active file still means "show the file"
      // when the Settings view is currently on top.
      if (get().activePath === path && !get().settingsActive) return;
      if (!deps.tabByPath(path)) return;
      set({ activePath: path, settingsActive: false });
      // The file may live in another split window: focus that window so
      // the visible editor and the active file never disagree.
      workspaceBridge.selectTab(path);
      deps.persistTabs();
      deps.scheduleRefresh(path);
    },

    async closeTab(path) {
      const tab = deps.tabByPath(path);
      if (!tab) return;
      // Hold idle/blur saves while the dialog decides; otherwise a
      // background save could land mid-dialog and make "Discard" lie.
      deps.cancelIdleSave(path);
      const key = normalizePath(path);
      runtime.suspendedSavePaths.add(key);
      // Suspension only covers the dialog: an explicit "Save" below must
      // not be gated as `blocked` by the same flag that holds background
      // idle/blur saves.
      let choice: string | null = null;
      try {
        if (tab.dirty) {
          choice = await message(i18n.t("store.closeTabMessage", { file: tab.fileName }), {
            title: i18n.t("store.closeTabTitle"),
            kind: "warning",
            buttons: {
              yes: i18n.t("store.closeTabSave"),
              no: i18n.t("store.closeTabDiscard"),
              cancel: i18n.t("store.closeTabCancel"),
            },
          });
          if (choice !== "Save" && choice !== "Discard") {
            // Cancelled: resume the normal idle-save cadence.
            if (deps.tabByPath(path)?.dirty) deps.scheduleIdleSave(path);
            return;
          }
        }
      } finally {
        runtime.suspendedSavePaths.delete(key);
      }
      if (choice === "Save") {
        const saved = await deps.saveTab(path);
        if (!isSavedResult(saved) || deps.tabByPath(path)?.dirty) return;
      }
      deps.removeTab(path);
    },
  };
}
