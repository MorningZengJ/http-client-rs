import { create, type StateCreator } from "zustand";
import { isTauri } from "@tauri-apps/api/core";
import { api } from "./api";
import { bumpDebug } from "./debug";
import i18n, { applyLanguage, rememberSystemLocale } from "./i18n";
import { applyThemeSafely } from "./editor/themeBridge";
import {
  HEADERS_EXTENSIONS,
  headersExtensionOf,
  headersFileName,
  headersTemplate,
  normalizeHeadersFileName,
  SUPPORTED_OPEN_EXTENSIONS,
} from "./editor/fileLanguage";
import { chooseActiveEnv } from "./envSelection";
import type { SaveResult } from "./saveDecision";
import { sanitizeHistory } from "./history";
import { notify } from "./notifications";
import { createConsoleSlice } from "./store/slices/console";
import { createConflictsSlice } from "./store/slices/conflicts";
import { createHistorySlice } from "./store/slices/history";
import { createSettingsSlice } from "./store/slices/settings";
import { createTabsSlice } from "./store/slices/tabs";
import { createRunSlice } from "./store/slices/run";
import { createStreamSlice } from "./store/slices/streams";
import { createWorkspaceSlice } from "./store/slices/workspace";
import { rememberActiveEnv } from "./store/envByFile";
import { activeTab } from "./store/selectors";
import { isAutoSaveBlocked, runtime } from "./store/runtime";
import type { AppState, NewFileKind, OpenTab } from "./store/types";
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
import { responseRefSignature } from "./responseRefs";
import { applySkin } from "./skins";
import { workspaceBridge } from "./workspaceBridge";
import { mergeImportEnvironment } from "./import/envFile";
import { removeStorage, writeStorage, writeStorageJson } from "./storage";
import type { AppSettings } from "./types";

const LS_ROOTS = "httpc.workspaceRoots";
const LS_TABS = "httpc.openTabs";
const LS_ACTIVE = "httpc.activeTab";
/** Pre-tabs key; read once as a migration fallback. */
const LS_LAST_FILE = "httpc.lastFile";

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

function joinPath(dir: string, name: string): string {
  const sep = dir.includes("\\") ? "\\" : "/";
  return dir.endsWith("/") || dir.endsWith("\\") ? dir + name : dir + sep + name;
}

/** Append the canonical extension for a kind; interceptors normalize
 *  `auth` → `auth.interceptor.js`, `auth.ts` → `auth.interceptor.ts`,
 *  and pass `auth.interceptor.ts` through untouched. */
function normalizeNewFileName(kind: NewFileKind, name: string): string {
  if (kind === "http") {
    return /\.(http|rest)$/i.test(name) ? name : `${name}.http`;
  }
  if (kind === "env") {
    return /\.json$/i.test(name) ? name : `${name}.json`;
  }
  if (kind === "headers") {
    // The base name is fixed; only the format extension is free.
    return normalizeHeadersFileName(name);
  }
  if (/\.interceptor\.(js|ts)$/i.test(name)) return name;
  const scripted = name.match(/^(.*)\.(js|ts)$/i);
  if (scripted) {
    return `${scripted[1]}.interceptor.${scripted[2].toLowerCase()}`;
  }
  return `${name}.interceptor.js`;
}

/**
 * Validate a New File name and resolve its absolute path. `a/b/name`
 * creates intermediate directories; empty segments, `.` and `..` are
 * rejected so the name cannot escape `dir`.
 */
function resolveNewFilePath(
  kind: NewFileKind,
  dir: string,
  fileName: string,
): { path: string } | { error: string } {
  const raw = fileName.trim();
  if (!raw) return { error: i18n.t("store.fileNameRequired") };
  const segments = raw.split(/[\\/]/).map((segment) => segment.trim());
  if (segments.some((segment) => segment === "" || segment === "." || segment === "..")) {
    return { error: i18n.t("store.fileNameInvalid") };
  }
  const lastRaw = segments.pop();
  if (lastRaw === undefined) {
    return { error: i18n.t("store.fileNameInvalid") };
  }
  const last = normalizeNewFileName(kind, lastRaw);
  const nestedDir = segments.reduce((acc, segment) => joinPath(acc, segment), dir);
  return { path: joinPath(nestedDir, last) };
}

const HTTP_TEMPLATE = "### New request\nGET https://example.com\n\n";
const ENV_TEMPLATE = '{\n  "dev": {\n    "host": "https://example.com"\n  }\n}\n';

/** Starter content for a new file of `kind` at `path`. */
function templateForNewFile(kind: NewFileKind, path: string): string {
  switch (kind) {
    case "http":
      return HTTP_TEMPLATE;
    case "env":
      return ENV_TEMPLATE;
    case "headers":
      // Unknown extensions never reach here: the name is normalized first.
      return headersTemplate(headersExtensionOf(path) ?? "yml");
    default:
      // The extension is already normalized: *.interceptor.js|ts.
      return /\.ts$/i.test(path) ? INTERCEPTOR_TEMPLATE_TS : INTERCEPTOR_TEMPLATE_JS;
  }
}

/**
 * The `.headers.*` file already present in `dir`, if any — checked on
 * disk (the tree may be stale or the folder not mounted). `exceptPath`
 * is the file about to be created; an existing file there is left to
 * `createFile` to report as a normal "already exists" collision.
 */
async function findExistingHeadersFile(dir: string, exceptPath: string): Promise<string | null> {
  for (const ext of HEADERS_EXTENSIONS) {
    const candidate = joinPath(dir, headersFileName(ext));
    if (samePath(candidate, exceptPath)) continue;
    try {
      // `readFile` resolves null when the file does not exist.
      if ((await api.readFile(candidate)) !== null) return candidate;
    } catch {
      // Unreadable (not missing): treat as present so we never add a
      // second file next to one we cannot inspect.
      return candidate;
    }
  }
  return null;
}
/**
 * Interceptor stub: working pass-through hooks plus commented examples
 * for every supported import style (Deno-style locals, https, npm:).
 *
 * Split by extension because the editor's Monaco TS service reads
 * types differently per language: the JS variant types hook params
 * via JSDoc (`@param {HttpRequest}`), the TS variant annotates them
 * (`request: HttpRequest`) — both resolve against the global API
 * declarations from `editor/interceptorTypes.ts`. Keep the shared
 * header in sync between the two.
 */
const INTERCEPTOR_TEMPLATE_COMMON = `// 目录拦截器：本文件对同目录下所有 .http 生效（仅同目录，不向上查找）。
// 执行顺序由 order() 返回值升序决定（缺省 0，平局按文件名）。
// 任一钩子抛异常或超时（5s）会阻断本次请求，并显示文件名；JS 异常附堆栈，
// 字段类型校验错误（如 body 被改成对象）则显示字段与实际 JSON 类型。
//
// 导入（Deno 风格，按需取消注释）：
// import { helper } from "./helper.ts";                 // 本地 TS/JS（自动剥离类型）
// import { fmt } from "../lib/format.js";               // 上级目录的本地 JS
// import * as remote from "https://example.com/mod.js"; // 在线 JS（磁盘缓存，每天自动清一次）
// import { z } from "npm:zod";                          // 经 esm.sh CDN 解析；裸包名不支持
// 钩子内可用全局异步 fetch(url, { method, headers, body })。
// 钩子内还可 await runRequest("auth.http", "login") 执行另一 .http 中的指定请求，
// 返回 { status, reason, url, headers, body, elapsedMs }；目标文件的拦截器、>> 保存与 > 提取均不执行。
// 钩子内还可 await resendRequest({ method, url, headers, body }) 直接发送脚本构造的请求
// 并拿到响应——典型用途：onResponse 检测未登录 → 登录后重发本请求（见下方示例）。
// 编辑器提供代码提示：悬停 runRequest / resendRequest / fetch / console / 钩子参数可查看文档与类型。
`;

const INTERCEPTOR_TEMPLATE_JS = `${INTERCEPTOR_TEMPLATE_COMMON}
/** 执行顺序：数值越小越先执行；缺省 0；可 async。 */
// export function order() { return 10; }

/**
 * 发送前拦截：原地修改 request，或返回替换对象（name/method/url/headers/body）；可 async。
 * @param {HttpRequest} request - 即将发送的请求
 */
export function onRequest(request) {
  // request.headers.Authorization = "Bearer <token>";
  // if (!request.url.startsWith("https://")) throw new Error("仅允许 https");
  return request;
}

/**
 * 收到响应后执行（先于 >> 保存与 > 提取）；可 async。
 * @param {HttpResponse} response - 收到的响应（elapsedMs 只读）
 * @param {HttpRequest} request - 对应的请求
 */
export function onResponse(response, request) {
  // if (response.status === 401) throw new Error("未授权：" + request.url);
  // response.headers["X-Debug"] = request.url;
  // 未登录自动重试（把钩子改为 async）：登录拿 token → 重发本请求 → 用重试响应替换本次响应。
  // 重试响应不会再次进入 onResponse；>> 保存与 > 提取拿到的都是重试后的响应。
  // if (response.status === 401 && response.body.includes("未登录") && !request.headers.Authorization) {
  //   const login = await runRequest("auth.http", "login");
  //   request.headers.Authorization = "Bearer " + JSON.parse(login.body).token;
  //   return await resendRequest(request);
  // }
}
`;

const INTERCEPTOR_TEMPLATE_TS = `${INTERCEPTOR_TEMPLATE_COMMON}
/** 执行顺序：数值越小越先执行；缺省 0；可 async。 */
// export function order(): number { return 10; }

/** 发送前拦截：原地修改 request，或返回替换对象（name/method/url/headers/body）；可 async。 */
export function onRequest(request: HttpRequest) {
  // request.headers.Authorization = "Bearer <token>";
  // if (!request.url.startsWith("https://")) throw new Error("仅允许 https");
  return request;
}

/** 收到响应后执行（先于 >> 保存与 > 提取）；可 async。 */
export function onResponse(response: HttpResponse, request: HttpRequest) {
  // if (response.status === 401) throw new Error("未授权：" + request.url);
  // response.headers["X-Debug"] = request.url;
  // 未登录自动重试（把钩子改为 async）：登录拿 token → 重发本请求 → 用重试响应替换本次响应。
  // 重试响应不会再次进入 onResponse；>> 保存与 > 提取拿到的都是重试后的响应。
  // if (response.status === 401 && response.body.includes("未登录") && !request.headers.Authorization) {
  //   const login = await runRequest("auth.http", "login");
  //   request.headers.Authorization = "Bearer " + JSON.parse(login.body).token;
  //   return await resendRequest(request);
  // }
}
`;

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

  /** Re-parse one tab's buffer: refresh request list and diagnostics. */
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
    try {
      const requests = await api.listRequests(path, tab.content);
      patchTab(path, { requests });
    } catch {
      // Buffer does not parse (mid-edit): keep the last good list;
      // diagnostics below explain what is wrong.
    }
    try {
      const diagnostics = await api.diagnostics(path, tab.content, tab.activeEnv);
      patchTab(path, { diagnostics });
    } catch {
      patchTab(path, { diagnostics: [] });
    }
    await refreshInheritedHeaders(path);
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
      // Settings first: the initial scan and every editor effect read
      // them (backend falls back to defaults if this call fails).
      try {
        const settings = await api.getSettings();
        set({ settings });
        // Apply persisted editor colors before any editor mounts (queued
        // by the theme bridge until the lazy editor chunk loads).
        applyThemeSafely(settings.editor_colors);
        // settings.toml is the source of truth over localStorage.
        applySkin(settings.skin);
        const osLocale =
          settings.language === "auto" ? await api.systemLocale().catch(() => null) : null;
        rememberSystemLocale(osLocale);
        applyLanguage(settings.language, osLocale);
      } catch {
        // Leave null; UI fallbacks mirror the backend defaults.
      }
      // History is independent of tabs; load before them so no run can
      // race this read (execute() needs a tab, and tabs open below).
      // Failure → empty history; never blocks the rest of the restore.
      // Read-only: saves happen only on mutations (execute/delete).
      try {
        const entries = sanitizeHistory(await api.loadHistory());
        set({ history: entries, selectedHistoryId: entries[0]?.id ?? null });
      } catch (error) {
        set({ history: [], selectedHistoryId: null });
        notify({
          level: "error",
          title: i18n.t("history.loadFailedTitle"),
          detail: String(error),
          source: i18n.t("source.history"),
        });
      }
      try {
        // Roots are backend-owned (settings.toml). Older builds kept
        // them in localStorage; adopt that list exactly once.
        let roots = get().settings?.workspace_roots ?? [];
        if (roots.length === 0) {
          const rawRoots = localStorage.getItem(LS_ROOTS);
          if (rawRoots) {
            const parsed: unknown = JSON.parse(rawRoots);
            if (Array.isArray(parsed)) {
              const legacy = parsed.filter((r): r is string => typeof r === "string");
              if (legacy.length > 0) {
                roots = await api.migrateWorkspaceRoots(legacy);
              }
            }
            // Adopted (or all stale): the legacy list must not be read
            // again after the user removes every root later.
            localStorage.removeItem(LS_ROOTS);
          }
        } else {
          localStorage.removeItem(LS_ROOTS);
        }
        applyRoots(roots);
        if (roots.length > 0) await rescan();

        let paths: string[] = [];
        const rawTabs = localStorage.getItem(LS_TABS);
        if (rawTabs) {
          const parsed: unknown = JSON.parse(rawTabs);
          if (Array.isArray(parsed)) {
            paths = parsed.filter((p): p is string => typeof p === "string");
          }
        } else {
          const lastFile = localStorage.getItem(LS_LAST_FILE);
          if (lastFile) paths = [lastFile];
        }

        for (const path of paths) {
          await get().openPath(path);
        }

        // Prefer the remembered active tab, else the last one opened.
        const remembered = localStorage.getItem(LS_ACTIVE);
        const target =
          remembered && paths.includes(remembered) ? remembered : paths[paths.length - 1];
        if (target) {
          const match = get().tabs.find((tab) => tab.path === target);
          if (match) {
            set({ activePath: match.path });
            persistTabs();
          }
        }
        // Restore is best-effort: a file deleted since last session is
        // simply not reopened (the failure is recorded as a notification).
      } catch {
        // Corrupt localStorage entries are not worth surfacing.
      }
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
      const envPath = joinPath(dir, "http-client.env.json");
      const open = tabByPath(envPath);
      if (open?.dirty) return i18n.t("import.envFileDirty");

      let existing: string | null;
      try {
        existing = await api.readFile(envPath);
      } catch (error) {
        return String(error);
      }
      const merged = mergeImportEnvironment(existing, envName.trim() || "imported", variables);
      if (!merged.ok) {
        const key = {
          invalidJson: "import.errors.invalidJson",
          invalidDocument: "import.errors.invalidDocument",
          invalidEnvironment: "import.errors.invalidEnvironment",
        } as const;
        return i18n.t(key[merged.reason]);
      }
      try {
        if (existing === null) {
          await api.createFile(envPath, merged.text);
          await rescan({ silent: true });
        } else {
          const outcome = await api.saveFile(envPath, merged.text, existing);
          if (outcome.status === "conflict") {
            return i18n.t("import.envFileDirty");
          }
        }
      } catch (error) {
        return String(error);
      }
      await refreshHttpEnvironments();
      return null;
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

/**
 * Keep the `<>` output index in sync with the active `.http` tab.
 * A tab switch clears it synchronously and rebuilds immediately for the
 * new `.http` tab; edits to `<>` lines, root-list changes, and output
 * settings changes refresh it after a short debounce. The refresh
 * itself is sequence-guarded, so stale responses are dropped.
 */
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
    void useStore.getState().refreshResponseRefIndex();
  }, 250);
}

useStore.subscribe((state, prev) => {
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
    useStore.setState({ responseRefIndex: {} });
    refIndexSignature = isHttp && tab ? responseRefSignature(tab.content) : "";
    refIndexOutputKey = outputKey;
    if (isHttp) void useStore.getState().refreshResponseRefIndex();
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

// Dev-only escape hatch mirroring `window.__monaco`: CDP probes drive
// store actions (save/flush/check) without depending on layout details.
if (import.meta.env.DEV) {
  (window as unknown as { __httpcStore?: typeof useStore }).__httpcStore = useStore;
}
