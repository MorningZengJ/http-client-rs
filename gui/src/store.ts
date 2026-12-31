import { create, type StateCreator } from "zustand";
import { isTauri } from "@tauri-apps/api/core";
import { api } from "./api";
import { bumpDebug } from "./debug";
import i18n from "./i18n";
import { SUPPORTED_OPEN_EXTENSIONS } from "./editor/fileLanguage";
import { chooseActiveEnv } from "./envSelection";
import type { SaveResult } from "./saveDecision";
import { notify } from "./notifications";
import {
  findExistingHeadersFile,
  joinPath,
  resolveNewFilePath,
  templateForNewFile,
} from "./store/services/newFile";
import { restoreSession } from "./store/services/sessionRestore";
import {
  installExternalCheckSubscription,
  installResponseRefIndexSubscription,
} from "./store/services/subscriptions";
import { LS_ACTIVE, LS_TABS } from "./store/storageKeys";
import { createConsoleSlice } from "./store/slices/console";
import { createConflictsSlice } from "./store/slices/conflicts";
import { createHistorySlice } from "./store/slices/history";
import { createSettingsSlice } from "./store/slices/settings";
import { createTabsSlice } from "./store/slices/tabs";
import { createRunSlice } from "./store/slices/run";
import { createStreamSlice } from "./store/slices/streams";
import { createWorkspaceSlice } from "./store/slices/workspace";
import { rememberActiveEnv } from "./store/envByFile";
import { isAutoSaveBlocked, runtime } from "./store/runtime";
import type { AppState, OpenTab } from "./store/types";
export type {
  AppState,
  FileConflict,
  FileKind,
  MergeApplyResult,
  NewFileKind,
  OpenTab,
  ScriptConsoleState,
} from "./store/types";
export {
  activeContent,
  activeTab,
  activeTabMeta,
  tabMeta,
  tabMetaAt,
  type TabMeta,
} from "./store/selectors";
import { basename, normalizePath, samePath } from "./path";
import { removeStorage, writeStorage, writeStorageJson } from "./storage";
import { workspaceBridge } from "./workspaceBridge";
import { writeImportEnvironment } from "./store/services/imports";

function hasPendingConflict(path: string): boolean {
  return useStore.getState().conflicts.some((conflict) => samePath(conflict.path, path));
}

function isSaveBlocked(path: string): boolean {
  return (
    isAutoSaveBlocked(path) ||
    hasPendingConflict(path) ||
    runtime.suspendedSavePaths.has(normalizePath(path)) ||
    runtime.diskBusyPaths.has(normalizePath(path))
  );
}

const createInitialState: StateCreator<AppState> = (set, get, store) => {
  function tabByPath(path: string): OpenTab | undefined {
    return get().tabs.find((tab) => tab.path === path);
  }

  function patchTab(path: string, patch: Partial<OpenTab>): void {
    set({
      tabs: get().tabs.map((tab) => (tab.path === path ? { ...tab, ...patch } : tab)),
    });
  }

  function persistTabs(): void {
    const { tabs, activePath } = get();
    writeStorageJson(
      LS_TABS,
      tabs.map((tab) => tab.path),
    );
    if (activePath) writeStorage(LS_ACTIVE, activePath);
    else removeStorage(LS_ACTIVE);
  }

  /**
   * Write `history.json` fire-and-forget. The payload is stringified
   * NOW (a later mutation must not mutate an in-flight write) and
   * writes are chained on `saveChain` so they land in mutation order.
   * Disk failures are non-fatal: the next mutation rewrites the full
   * current state.
   */
  /** Queue a debounced re-analysis of `path` (request list + diagnostics). */
  function scheduleRefresh(path: string | null): void {
    if (!path) return;
    runtime.pendingRefresh.add(path);
    if (runtime.refreshTimer) return;
    runtime.refreshTimer = setTimeout(() => {
      runtime.refreshTimer = null;
      const paths = [...runtime.pendingRefresh];
      runtime.pendingRefresh.clear();
      for (const p of paths) void refreshNow(p);
    }, 250);
  }

  /** Queue `path` for the optional idle save. With the IDEA-style
   *  default (`auto_save_idle_secs = 0`) this is a no-op: saves happen
   *  on blur, before a run, on close, or via Ctrl+S. */
  function scheduleIdleSave(path: string): void {
    const idleSecs = get().settings?.auto_save_idle_secs ?? 0;
    if (idleSecs <= 0 || isSaveBlocked(path)) return;
    runtime.pendingIdleSave.add(path);
    // Every edit restarts the idle window (IDEA's "if idle for N sec").
    if (runtime.idleSaveTimer) clearTimeout(runtime.idleSaveTimer);
    runtime.idleSaveTimer = setTimeout(() => {
      runtime.idleSaveTimer = null;
      const paths = [...runtime.pendingIdleSave];
      runtime.pendingIdleSave.clear();
      for (const p of paths) void saveTab(p);
    }, idleSecs * 1000);
  }

  /** Drop any pending idle save for `path` (explicit save or close). */
  function cancelIdleSave(path: string): void {
    runtime.pendingIdleSave.delete(path);
  }

  /** Coalesce env-file watcher events into one environment refresh. */
  function scheduleEnvRefresh(): void {
    if (runtime.envRefreshTimer) return;
    runtime.envRefreshTimer = setTimeout(() => {
      runtime.envRefreshTimer = null;
      void refreshHttpEnvironments();
    }, 250);
  }

  /** Coalesce `.headers.*` change events into one preview refresh. */
  function scheduleHeadersRefresh(): void {
    if (runtime.headersRefreshTimer) return;
    runtime.headersRefreshTimer = setTimeout(() => {
      runtime.headersRefreshTimer = null;
      for (const tab of get().tabs) {
        if (tab.kind === "http") void refreshInheritedHeaders(tab.path);
      }
    }, 250);
  }

  /**
   * Recompute the directory header-rule preview for one `.http` tab.
   * Kept separate from the request/diagnostics pass: `.headers.*` files
   * change independently of the buffer. Results computed against an older
   * content/environment snapshot are dropped rather than anchored wrong.
   */
  async function refreshInheritedHeaders(path: string): Promise<void> {
    const tab = tabByPath(path);
    if (!tab || tab.kind !== "http") return;
    const content = tab.content;
    const environment = tab.activeEnv;
    try {
      const preview = await api.previewInheritedHeaders(path, content, environment);
      const current = tabByPath(path);
      if (!current || current.content !== content || current.activeEnv !== environment) return;
      patchTab(path, { inheritedHeaders: preview.blocks });
    } catch {
      // A mid-edit parse failure must not leave anchors on stale lines.
      const current = tabByPath(path);
      if (current && current.content === content && current.activeEnv === environment) {
        patchTab(path, { inheritedHeaders: [] });
      }
    }
  }

  /** Re-parse one tab's buffer with one IPC call: requests, diagnostics
   *  and the inherited-header preview all land in a single `patchTab`. */
  async function refreshNow(path: string): Promise<void> {
    const tab = tabByPath(path);
    if (!tab) return;
    if (tab.kind !== "http") {
      // JSON tabs are validated by Monaco's JSON language service;
      // the .http analyze module would misread JSON as request syntax.
      if (
        tab.requests.length > 0 ||
        tab.diagnostics.length > 0 ||
        tab.inheritedHeaders.length > 0
      ) {
        patchTab(path, { requests: [], diagnostics: [], inheritedHeaders: [] });
      }
      return;
    }
    const content = tab.content;
    const environment = tab.activeEnv;
    try {
      const result = await api.analyzeBuffer(path, content, environment);
      const current = tabByPath(path);
      if (!current || current.content !== content || current.activeEnv !== environment) return;
      patchTab(path, {
        // `null` means the buffer does not parse (mid-edit): keep the
        // last good request list; diagnostics explain what is wrong.
        requests: result.requests ?? current.requests,
        diagnostics: result.diagnostics,
        inheritedHeaders: result.inherited_headers.blocks,
      });
    } catch {
      const current = tabByPath(path);
      if (!current || current.content !== content || current.activeEnv !== environment) return;
      patchTab(path, { diagnostics: [], inheritedHeaders: [] });
    }
  }

  /**
   * Re-read environment names from disk for every open `.http` tab.
   * Called after an environment file is created or saved. Buffer
   * contents are left untouched — only `environments`/`activeEnv` are
   * merged, keeping the user's selection when it still exists.
   */
  async function refreshHttpEnvironments(): Promise<void> {
    for (const tab of get().tabs.filter((t) => t.kind === "http")) {
      try {
        const opened = await api.openFile(tab.path);
        const current = tabByPath(tab.path);
        if (!current) continue; // closed while we were reading
        const environments = opened.environments;
        const activeEnv = chooseActiveEnv({
          currentActiveEnv: current.activeEnv,
          availableEnvironments: environments,
          fallbackEnvironment: opened.active_environment,
        });
        patchTab(tab.path, { environments, activeEnv });
        // Self-heal the per-file map when the user edits env files.
        rememberActiveEnv(tab.path, activeEnv);
        scheduleRefresh(tab.path);
      } catch {
        // Unreadable file: keep the tab's last known environment list.
      }
    }
  }

  /**
   * Single-flight full tree scan. A scan requested while another is
   * running is coalesced into one rerun with the latest roots; results
   * whose root snapshot or sequence is stale are discarded.
   */
  async function rescan(options: { silent?: boolean } = {}): Promise<void> {
    if (runtime.scanBusy) {
      runtime.scanQueued = {
        silent: (runtime.scanQueued?.silent ?? true) && (options.silent ?? false),
      };
      return;
    }
    runtime.scanBusy = true;
    let next: { silent: boolean } | null = { silent: options.silent ?? false };
    try {
      while (next) {
        const { silent } = next;
        next = null;
        const seq = ++runtime.scanSeq;
        const roots = get().workspaceRoots;
        if (roots.length === 0) {
          set({ workspace: [] });
        } else {
          try {
            bumpDebug("scans");
            const workspace = await api.scanWorkspace(roots);
            if (seq === runtime.scanSeq && get().workspaceRoots === roots) {
              set({ workspace });
            }
          } catch (error) {
            if (seq === runtime.scanSeq) {
              if (silent) {
                console.warn("workspace scan failed", error);
              } else {
                notify({
                  level: "error",
                  title: i18n.t("store.scanFailedTitle"),
                  detail: String(error),
                  source: i18n.t("source.scan"),
                });
              }
            }
          }
        }
        if (runtime.scanQueued) {
          next = runtime.scanQueued;
          runtime.scanQueued = null;
        }
      }
    } finally {
      runtime.scanBusy = false;
    }
  }

  function warnWatcherFailure(failures: { path: string; error: string }[]): void {
    if (runtime.watchWarned) return;
    runtime.watchWarned = true;
    const first = failures[0];
    notify({
      level: "warning",
      title: i18n.t("workspace.watcherUnavailableTitle"),
      detail: first
        ? i18n.t("workspace.watcherUnavailableDetail", {
            path: first.path || "workspace",
            error: first.error,
          })
        : i18n.t("workspace.watcherUnavailableFallback"),
      source: i18n.t("source.workspace"),
    });
  }

  /** Rebuild the backend watcher, serialized so last-roots-wins holds. */
  function syncWorkspaceWatcher(): void {
    if (!isTauri()) return;
    const roots = [...get().workspaceRoots];
    runtime.watchChain = runtime.watchChain
      .then(() => api.watchWorkspace(roots))
      .then((report) => {
        if (report.failed.length > 0) warnWatcherFailure(report.failed);
      })
      .catch((error) => {
        warnWatcherFailure([{ path: "", error: String(error) }]);
      });
  }

  /** Publish the backend-owned roots and keep the watcher in sync. */
  function applyRoots(next: string[]): void {
    const deduped: string[] = [];
    for (const root of next) {
      if (!deduped.some((existing) => samePath(existing, root))) {
        deduped.push(root);
      }
    }
    set({ workspaceRoots: deduped });
    syncWorkspaceWatcher();
  }

  function removeTab(path: string): void {
    const oldTabs = get().tabs;
    const closedIndex = oldTabs.findIndex((tab) => samePath(tab.path, path));
    if (closedIndex < 0) return;
    const tab = oldTabs[closedIndex]!;
    cancelIdleSave(tab.path);
    runtime.pendingIdleSave.delete(tab.path);
    runtime.pendingRefresh.delete(tab.path);
    rememberActiveEnv(tab.path, null);
    const remaining = oldTabs.filter((_, index) => index !== closedIndex);
    let activePath = get().activePath;
    if (activePath === tab.path) {
      activePath = remaining[Math.min(closedIndex, remaining.length - 1)]?.path ?? null;
    }
    set({
      tabs: remaining,
      activePath,
      conflicts: get().conflicts.filter((conflict) => !samePath(conflict.path, tab.path)),
    });
    persistTabs();
    // Drop the closed file from the editor layout; an emptied window is
    // folded away by the workspace's own normalization.
    workspaceBridge.closeTab(tab.path);
  }

  const conflicts = createConflictsSlice(set, get, {
    tabByPath,
    patchTab,
    cancelIdleSave,
    scheduleIdleSave,
    scheduleRefresh,
    refreshHttpEnvironments,
    scheduleEnvRefresh,
    scheduleHeadersRefresh,
    removeTab,
    isSaveBlocked,
  });

  /** Save through the conflict slice; kept for the helpers that stay here
   *  (`scheduleIdleSave`) and for the tab/run slice dependencies. */
  function saveTab(path: string): Promise<SaveResult> {
    return conflicts.saveTab(path);
  }

  return {
    ...createConsoleSlice(set, get, store),
    ...createStreamSlice(set, get, store),
    ...createHistorySlice(set, get, store),
    ...createSettingsSlice(set, get, store),
    ...conflicts.slice,
    ...createTabsSlice(set, get, {
      tabByPath,
      persistTabs,
      scheduleRefresh,
      scheduleIdleSave,
      cancelIdleSave,
      saveTab,
      removeTab,
    }),
    ...createWorkspaceSlice(set, get, {
      applyRoots,
      rescan,
      cancelIdleSave,
      persistTabs,
      scheduleIdleSave,
    }),
    ...createRunSlice(set, get, {
      tabByPath,
      patchTab,
      saveTab,
      scheduleIdleSave,
      scheduleRefresh,
    }),
    pendingReveal: null,
    pendingFold: null,
    cursor: { line: 1, column: 1 },
    formatter: null,
    offline: false,

    syncFromModel(next) {
      const state = get();
      if (
        state.activePath === next.activePath &&
        state.settingsOpen === next.settingsOpen &&
        state.settingsActive === next.settingsActive
      ) {
        return;
      }
      set(next);
    },
    toggleOffline() {
      set({ offline: !get().offline });
    },

    async restoreSession() {
      await restoreSession({ set, get, applyRoots, rescan, persistTabs });
    },

    async createNewFile(kind, dir, fileName) {
      const resolved = resolveNewFilePath(kind, dir, fileName);
      if ("error" in resolved) return resolved.error;
      const path = resolved.path;
      // Only one `.headers.*` is honoured per directory (yml > yaml >
      // json > toml); a second one would be silently ignored, so refuse
      // and point at the file that is in effect.
      if (kind === "headers") {
        const existing = await findExistingHeadersFile(dir, path);
        if (existing) {
          return i18n.t("newFile.headersExists", { name: basename(existing) });
        }
      }
      try {
        await api.createFile(path, templateForNewFile(kind, path));
      } catch (error) {
        return String(error);
      }
      await rescan();
      await get().openPath(path);
      if (kind === "env") await refreshHttpEnvironments();
      if (kind === "headers") scheduleHeadersRefresh();
      return null;
    },

    async createHttpFileWithContent(dir, fileName, content) {
      const resolved = resolveNewFilePath("http", dir, fileName);
      if ("error" in resolved) return resolved.error;
      try {
        await api.createFile(resolved.path, content);
      } catch (error) {
        return String(error);
      }
      await rescan();
      await get().openPath(resolved.path);
      return null;
    },

    async writeImportEnvironment(dir, envName, variables) {
      return writeImportEnvironment(
        {
          isDirty: (path) => tabByPath(path)?.dirty ?? false,
          rescan,
          refreshEnvironments: refreshHttpEnvironments,
        },
        dir,
        envName,
        variables,
      );
    },

    async newEnvironmentFile(dir) {
      const path = joinPath(dir, "http-client.env.json");
      const failure = await get().createNewFile("env", dir, "http-client.env.json");
      // Second click: the file is already there — opening it fulfills
      // "create and open" instead of erroring. The message wording is
      // anchored by the Rust test in commands.rs.
      if (failure?.includes("file already exists")) {
        await get().openPath(path);
        return;
      }
      if (failure) {
        notify({
          level: "error",
          title: i18n.t("store.createEnvFailedTitle"),
          detail: failure,
          source: i18n.t("source.create"),
        });
      }
    },

    async openFilePicker() {
      try {
        const selected = await api.pickFile([
          { name: i18n.t("store.filterHttp"), extensions: ["http", "rest"] },
          {
            name: i18n.t("store.filterCode"),
            extensions: [...SUPPORTED_OPEN_EXTENSIONS],
          },
          { name: i18n.t("store.filterAll"), extensions: ["*"] },
        ]);
        if (selected) await get().openPath(selected);
      } catch (error) {
        notify({
          level: "error",
          title: i18n.t("store.openFailedTitle"),
          detail: String(error),
          source: i18n.t("source.open"),
        });
      }
    },

    setContent(content) {
      const path = get().activePath;
      if (!path) return;
      get().setContentAt(path, content);
    },
    setContentAt(path, content) {
      const tab = tabByPath(path);
      // Programmatic store→model sync (silent reload, `<>` insert) fires
      // Monaco's onChange with the content the store already has. Do not
      // re-dirty or schedule a write for it.
      if (!tab || tab.content === content) return;
      patchTab(path, { content, dirty: true });
      scheduleRefresh(path);
      scheduleIdleSave(path);
    },

    selectRequest(index) {
      const path = get().activePath;
      if (!path) return;
      patchTab(path, { selectedIndex: index });
    },

    setActiveEnv(env, path = get().activePath ?? undefined) {
      if (!path) return;
      patchTab(path, { activeEnv: env });
      rememberActiveEnv(path, env);
      scheduleRefresh(path);
    },

    async save() {
      const path = get().activePath;
      if (!path) return;
      await saveTab(path);
    },

    setPendingReveal(target) {
      set({ pendingReveal: target });
    },

    clearPendingFold(seq) {
      if (get().pendingFold?.seq === seq) set({ pendingFold: null });
    },

    requestFold(path, lines, content) {
      if (lines.length === 0) return;
      set({
        pendingFold: { path, lines, seq: ++runtime.foldSeq, content },
      });
    },

    setCursor(line, column) {
      set({ cursor: { line, column } });
    },

    registerFormatter(formatter) {
      set({ formatter });
    },
  };
};

export function createAppStore() {
  return create<AppState>(createInitialState);
}

export const useStore = createAppStore();
installResponseRefIndexSubscription(useStore);
installExternalCheckSubscription(useStore);

// Dev-only escape hatch mirroring `window.__monaco`: CDP probes drive
// store actions (save/flush/check) without depending on layout details.
if (import.meta.env.DEV) {
  (window as unknown as { __httpcStore?: typeof useStore }).__httpcStore = useStore;
}
