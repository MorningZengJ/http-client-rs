import { create } from "zustand";
import { isTauri } from "@tauri-apps/api/core";
import { ask, message } from "@tauri-apps/plugin-dialog";
import { api } from "./api";
import { bumpDebug } from "./debug";
import i18n, { applyLanguage, rememberSystemLocale } from "./i18n";
import { monaco } from "./editor/setup";
import { applyHttpTheme } from "./editor/httpThemeRuntime";
import {
  HEADERS_EXTENSIONS,
  headersExtensionOf,
  headersFileName,
  headersTemplate,
  isEnvPath,
  kindForPath,
  normalizeHeadersFileName,
  SUPPORTED_OPEN_EXTENSIONS,
  type FileKind,
} from "./editor/fileLanguage";
import { analyzeMerge, mergeTooLarge } from "./editor/merge";
import { classifyExternalChange } from "./externalChange";
import { locateHistoryRequest, sanitizeHistory, upsertHistory } from "./history";
import {
  appendConsoleEntry,
  consoleRunsFromResults,
  hasConsoleOutput,
  type ScriptConsoleEntry,
} from "./consolePayload";
import { notify } from "./notifications";
import { useLayout } from "./layout";
import { basename, isPathWithin, normalizePath, parentDir, samePath } from "./path";
import { describeRunError } from "./scriptDebug";
import {
  collectResponseRefs,
  insertResponseRefs,
  responseRefSignature,
} from "./responseRefs";
import { applySkin } from "./skins";
import { workspaceBridge } from "./workspaceBridge";
import { SETTINGS_TAB_ID } from "./workspaceModel";
import { mergeImportEnvironment } from "./import/envFile";
import { pathsTouchedBy, topmostPaths } from "./workspaceSelection";
import type {
  AppSettings,
  DeleteOutcome,
  Diagnostic,
  HistoryEntry,
  RedoOutcome,
  RequestSummary,
  RunResult,
  SkinKind,
  UndoOutcome,
  WorkspaceNode,
} from "./types";

const LS_ROOTS = "httpc.workspaceRoots";
const LS_TABS = "httpc.openTabs";
const LS_ACTIVE = "httpc.activeTab";
/** Pre-tabs key; read once as a migration fallback. */
const LS_LAST_FILE = "httpc.lastFile";
/** Per-file "Run with" selection: absolute .http path → environment name. */
const LS_ENV_BY_FILE = "httpc.activeEnvByFile";

type EnvByFile = Record<string, string>;

/** Loaded once at import, before any openPath/restoreSession runs. */
function loadEnvByFile(): EnvByFile {
  try {
    const raw = localStorage.getItem(LS_ENV_BY_FILE);
    return raw ? (JSON.parse(raw) as EnvByFile) : {};
  } catch {
    return {};
  }
}

const envByFile: EnvByFile = loadEnvByFile();

/** Persist the remembered environment for a file (null clears it). */
function rememberActiveEnv(path: string, env: string | null): void {
  if (env) envByFile[path] = env;
  else delete envByFile[path];
  try {
    localStorage.setItem(LS_ENV_BY_FILE, JSON.stringify(envByFile));
  } catch {
    // Storage full/unavailable: in-memory map still serves this session.
  }
}

/** What kind of editor a tab gets: `.http` requests, env JSON, interceptor scripts, or any other opened file. */
export type { FileKind } from "./editor/fileLanguage";
/** New File dialog kinds (everything except arbitrary external files). */
export type NewFileKind = Exclude<FileKind, "file">;

/** One open editor tab with its own buffer and derived state. */
export interface OpenTab {
  /** Absolute path; also Monaco's model URI key. */
  path: string;
  /** Basename, shown on the tab. */
  fileName: string;
  kind: FileKind;
  content: string;
  dirty: boolean;
  /**
   * Content that was last common to the buffer and disk. The 3-way merge
   * base when the disk changes under a dirty buffer.
   */
  mergeBase: string;
  /**
   * Content last observed on disk. Updated on open, every inspected
   * external change, and every successful save; `null` means the file is
   * known to be missing. Used to suppress echoes of our own writes.
   */
  lastDiskContent: string | null;
  requests: RequestSummary[];
  selectedIndex: number | null;
  environments: string[];
  activeEnv: string | null;
  diagnostics: Diagnostic[];
  results: RunResult[];
}

/** A file that changed on disk while its tab had unsaved edits. */
export interface FileConflict {
  path: string;
  fileName: string;
  /** Observed disk content; `null` when the file was deleted. */
  diskContent: string | null;
  /** Buffer snapshot when the conflict was detected. */
  bufferContent: string;
  /** 3-way merge base snapshot. */
  baseContent: string;
  /** Clean diff3 result, available when the change merges automatically. */
  merged: string | null;
  /** True when the file is too large to merge (or has no disk content). */
  mergeUnavailable: boolean;
}

/** Outcome of one save attempt; callers treat "saved"/"clean" as success. */
export type SaveResult =
  | "saved"
  | "clean"
  | "conflict"
  | "failed"
  | "blocked"
  | "closed";

/** Payload shown in the script console tool window: a standalone
 *  preview run, the buffered output of a failed `.http` run, or the
 *  per-request output of a successful one. */
export type ScriptConsoleState = ScriptConsoleEntry;

export interface AppState {
  /** Open tabs in MRU-agnostic creation order. */
  tabs: OpenTab[];
  /** Path of the visible tab; `null` when no tab is open. */
  activePath: string | null;
  /**
   * The latest "select this file in the workspace tree" request (IDEA's
   * always-select-opened-file behavior). `seq` makes repeated requests
   * for the same path distinct.
   */
  treeSelectRequest: { path: string; seq: number } | null;
  /** Ask the workspace tree to collapse its selection to `path`. */
  selectInTree: (path: string) => void;
  running: boolean;
  /**
   * Cursor target to apply once `path` becomes the active tab — set by
   * Ctrl+click jumps that open another file; cleared by the editor
   * once applied.
   */
  pendingReveal: { path: string; line: number; column: number } | null;
  /**
   * Script-console entries, newest last — one per run (preview, failed
   * or successful `.http` batch) that produced output. Entries persist
   * for the app's lifetime and are only removed by the console's clear
   * button (`clearScriptConsole`); a hidden window lights the stripe
   * dot until `markScriptConsoleRead` fires.
   */
  scriptConsole: ScriptConsoleEntry[];
  /**
   * A run landed console output while the console tool window was
   * hidden. Cleared by `markScriptConsoleRead` when the panel renders;
   * drives the stripe dot badge.
   */
  scriptConsoleUnread: boolean;
  /**
   * `<>` groups to fold once the editor has applied `content` — set by
   * execute() after an auto-insert, consumed (and cleared) by the
   * editor tab content.
   * `seq` disambiguates repeated requests for the same lines.
   */
  pendingFold: {
    path: string;
    lines: number[];
    seq: number;
    content: string;
  } | null;
  /**
   * Editor cursor (Ln/Col) for the status bar — fed by Monaco events
   * in the editor tab content; stale once no tab is open (the bar hides the
   * segment then, so it is never displayed).
   */
  cursor: { line: number; column: number };
  /**
   * Formats the active buffer, registered by the active editor tab for
   * the status bar's 格式化 button; `null` while no pane is mounted.
   */
  formatter: (() => void) | null;
  setCursor: (line: number, column: number) => void;
  registerFormatter: (formatter: (() => void) | null) => void;
  /**
   * Saves the Settings draft, registered by `SettingsView` while the
   * settings tab is mounted. Global Ctrl+S consults this when
   * `settingsActive` is true, so the shortcut honours the page's
   * dirty/conflict validation instead of saving the file underneath.
   */
  settingsSave: (() => Promise<void>) | null;
  registerSettingsSave: (save: (() => Promise<void>) | null) => void;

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
  /** Rebuild `responseRefIndex` for the active `.http` tab. */
  refreshResponseRefIndex: () => Promise<void>;

  /**
   * Loaded from `settings.toml` at startup; `null` until the first
   * load resolves (readers use fallbacks meanwhile). Saving happens
   * through the settings dialog, never from here.
   */
  settings: AppSettings | null;
  /**
   * The Settings workspace tab exists in the tab strip. It is a
   * singleton pseudo-tab: never a file, never saved, never restored
   * into the session.
   */
  settingsOpen: boolean;
  /** The Settings view is the visible surface (a file tab may also be
   *  active underneath; switching back restores it untouched). */
  settingsActive: boolean;
  /**
   * Category shown by the Settings view. Lives here (not in the view)
   * so switching tabs or reopening keeps the last location, and
   * `openSettings(category)` can route from other pages.
   */
  settingsCategory: string;
  /** The settings draft has unsaved edits (set by SettingsView). */
  settingsDirty: boolean;
  /**
   * Simulated offline (status bar toggle), session-only: runs fail
   * fast until switched back; never persisted, restarts online.
   */
  offline: boolean;
  /**
   * Request-history rows, newest first — global, not per-tab. The
   * Request/Response panels follow `selectedHistoryId`, never the
   * active tab, so file/Requests-list navigation cannot disturb them.
   */
  history: HistoryEntry[];
  /** Id of the entry the panels display; null = empty state. */
  selectedHistoryId: string | null;
  /**
   * Files that changed on disk while their buffer had unsaved edits.
   * The dialog shows the head; resolving it reveals the next one.
   */
  conflicts: FileConflict[];
  /** Watcher `file-changed`: inspect only tabs under these paths. */
  handleFileChanges: (paths: string[]) => void;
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
  setSettings: (settings: AppSettings) => void;
  /** Persist + apply a skin immediately (appearance page, click-to-commit). */
  commitSkin: (skin: SkinKind) => Promise<void>;
  /** Open (or focus) the Settings tab, optionally routed to a category. */
  openSettings: (category?: string) => void;
  /** Close the Settings tab and drop its draft. */
  closeSettings: () => void;
  /** Show the Settings view again (it is open but a file is active). */
  activateSettings: () => void;
  /** Close the Settings tab, confirming first when the draft is dirty. */
  requestCloseSettings: () => Promise<void>;
  /** Switch the Settings category (persists across tab switches). */
  setSettingsCategory: (category: string) => void;
  setSettingsDirty: (dirty: boolean) => void;
  /**
   * Reconcile the global UI state with the workspace model after a
   * layout change. The model is the source of truth for the active
   * file and for the Settings tab; this only writes store fields (it
   * never calls back into the bridge, so no update loop can form).
   */
  syncFromModel: (next: {
    activePath: string | null;
    settingsOpen: boolean;
    settingsActive: boolean;
  }) => void;
  /** Flip the simulated offline flag that gates `runSelected`/`runAll`. */
  toggleOffline: () => void;

  restoreSession: () => Promise<void>;
  /** Open `path` in a tab, or focus its tab when already open. */
  openPath: (path: string) => Promise<void>;
  activateTab: (path: string) => void;
  /** Close a tab, prompting to save when it has unsaved changes. */
  closeTab: (path: string) => Promise<void>;
  /** Create `dir/fileName` and open it. The name may contain `/` (or
   *  `\`) to create intermediate directories; the canonical extension
   *  is appended to the final segment when missing. Returns an error
   *  message for inline display, or null on success. */
  createNewFile: (
    kind: NewFileKind,
    dir: string,
    fileName: string,
  ) => Promise<string | null>;
  /** Create a `.http` file from imported text, refresh the tree and open
   *  it. Returns an error message for inline display, or null on success. */
  createHttpFileWithContent: (
    dir: string,
    fileName: string,
    content: string,
  ) => Promise<string | null>;
  /** Merge imported variable values into `dir/http-client.env.json`
   *  (opt-in from the import dialog). Returns an error message or null. */
  writeImportEnvironment: (
    dir: string,
    envName: string,
    variables: Record<string, string>,
  ) => Promise<string | null>;
  /** Run-with's "New environment file…": create the default
   *  `http-client.env.json` in `dir` and open it — no name prompt.
   *  When the file already exists, just open it. */
  newEnvironmentFile: (dir: string) => Promise<void>;
  /** System file picker for opening a `.http`/`.rest` file directly. */
  openFilePicker: () => Promise<void>;
  addFolder: () => Promise<void>;
  removeFolder: (path: string) => Promise<void>;
  rescanWorkspace: () => Promise<void>;
  /** Debounced silent rescan used by the watcher/focus fallback. */
  scheduleWorkspaceRefresh: () => void;
  /** Move the given files/folders to the system Recycle Bin. */
  deleteWorkspacePaths: (paths: string[]) => Promise<DeleteOutcome>;
  /** Restore the last workspace deletion; null when nothing to undo. */
  undoWorkspaceDelete: () => Promise<UndoOutcome | null>;
  /** Re-delete the most recently undone workspace deletion. */
  redoWorkspaceDelete: () => Promise<RedoOutcome | null>;
  setContent: (content: string) => void;
  /** Write a tab's buffer by path (per-tab editor content). */
  setContentAt: (path: string, content: string) => void;
  selectRequest: (index: number) => void;
  /** Show one history entry in the Request/Response panels. */
  selectHistory: (id: string) => void;
  /** Drop a history row (never touches the source .http file). */
  deleteHistory: (id: string) => void;
  /** Set a file's active environment; defaults to the globally active
   *  tab (split panes pass their own file explicitly). */
  setActiveEnv: (env: string | null, path?: string) => void;
  runSelected: () => Promise<void>;
  runAll: () => Promise<void>;
  /** Append a payload to the script console (revealing the window). */
  openScriptConsole: (state: ScriptConsoleState) => void;
  /** Append a payload to the script console without revealing the
   *  window; marks it unread when hidden (stripe dot badge). */
  setScriptConsole: (state: ScriptConsoleState) => void;
  /** Drop every console entry (the console's clear button). */
  clearScriptConsole: () => void;
  /** Clear the console unread flag once the panel is on screen. */
  markScriptConsoleRead: () => void;
  /** Run the active interceptor tab's script standalone. */
  runScript: () => Promise<void>;
  /** Re-run a history entry from its source file (re-parsed, current env). */
  rerunHistory: (id: string) => Promise<void>;
  save: () => Promise<void>;
  setPendingReveal: (target: AppState["pendingReveal"]) => void;
  /** Clear `pendingFold` if `seq` still owns it (newer runs win). */
  clearPendingFold: (seq: number) => void;
  /** Fold `<>` groups after a format replaced the buffer. */
  requestFold: (path: string, lines: number[], content: string) => void;
}

export type MergeApplyResult =
  | "applied"
  | "buffer-changed"
  | "disk-changed"
  | "failed"
  | "missing";

/** Selector: the visible tab, or `null`. */
export function activeTab(state: AppState): OpenTab | null {
  return state.tabs.find((tab) => tab.path === state.activePath) ?? null;
}

/** Debounce handle for the analyze refresh (list + diagnostics). */
let refreshTimer: ReturnType<typeof setTimeout> | null = null;
/** Tabs whose buffer changed since the last flush. */
const pendingRefresh = new Set<string>();
/** Paths with an `openPath` call in flight (double-click guard). */
const openingPaths = new Set<string>();
/** Tabs with unsaved edits waiting for the optional idle save. */
const pendingIdleSave = new Set<string>();
let idleSaveTimer: ReturnType<typeof setTimeout> | null = null;

/** Single-flight guard for workspace scans: overlapping scans collapse. */
let scanSeq = 0;
let scanBusy = false;
let scanQueued: { silent: boolean } | null = null;
/** Debounce handle for watcher/focus-driven silent rescans. */
let workspaceRefreshTimer: ReturnType<typeof setTimeout> | null = null;
/** Serialized watcher rebuilds (last roots win, in call order). */
let watchChain: Promise<void> = Promise.resolve();
let watchWarned = false;
/** Saves currently in flight, per path (deletion/checks await them). */
const inFlightSaves = new Map<string, Promise<SaveResult>>();
/** Paths whose save must not run while a deletion is in flight. */
let autoSaveBlocked: string[] = [];
/** Paths with a save suspended by a UI prompt (e.g. close-tab dialog). */
const suspendedSavePaths = new Set<string>();
/** Paths being rewritten from disk or by a merge (blocks races with saves). */
const diskBusyPaths = new Set<string>();
/** External checks currently running, per path (events coalesce). */
const externalChecksBusy = new Set<string>();
/** Paths that changed again while a check was running. */
const externalRecheck = new Set<string>();
/** Deleted paths already reported (avoid notification spam). */
const missingNotified = new Set<string>();
/** Coalesces env-file events into one environment-list refresh. */
let envRefreshTimer: ReturnType<typeof setTimeout> | null = null;
/** Single-flight guard for `flushBeforeClose`. */
let closingFlush: Promise<boolean> | null = null;
/** Deleted paths that an in-flight `openPath` must not resurrect. */
const recentlyDeleted = new Map<string, number>();
/** Paths restored by the last undo (redo dirty-tab guard). */
let lastUndoRestored: string[] = [];
const RECENTLY_DELETED_MS = 10_000;

function isAutoSaveBlocked(path: string): boolean {
  return autoSaveBlocked.some((blocked) => isPathWithin(path, blocked));
}

function hasPendingConflict(path: string): boolean {
  return useStore
    .getState()
    .conflicts.some((conflict) => samePath(conflict.path, path));
}

function isSaveBlocked(path: string): boolean {
  return (
    isAutoSaveBlocked(path) ||
    hasPendingConflict(path) ||
    suspendedSavePaths.has(normalizePath(path)) ||
    diskBusyPaths.has(normalizePath(path))
  );
}

function isSavedResult(result: SaveResult): boolean {
  return result === "saved" || result === "clean";
}

function markRecentlyDeleted(paths: string[]): void {
  const until = Date.now() + RECENTLY_DELETED_MS;
  for (const path of paths) recentlyDeleted.set(normalizePath(path), until);
}

function clearRecentlyDeleted(paths: string[]): void {
  for (const path of paths) recentlyDeleted.delete(normalizePath(path));
}

function isRecentlyDeleted(path: string): boolean {
  const key = normalizePath(path);
  const until = recentlyDeleted.get(key);
  if (until === undefined) return false;
  if (Date.now() <= until) return true;
  recentlyDeleted.delete(key);
  return false;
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
  if (
    segments.some(
      (segment) => segment === "" || segment === "." || segment === "..",
    )
  ) {
    return { error: i18n.t("store.fileNameInvalid") };
  }
  const lastRaw = segments.pop();
  if (lastRaw === undefined) {
    return { error: i18n.t("store.fileNameInvalid") };
  }
  const last = normalizeNewFileName(kind, lastRaw);
  const nestedDir = segments.reduce(
    (acc, segment) => joinPath(acc, segment),
    dir,
  );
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
      return /\.ts$/i.test(path)
        ? INTERCEPTOR_TEMPLATE_TS
        : INTERCEPTOR_TEMPLATE_JS;
  }
}

/**
 * The `.headers.*` file already present in `dir`, if any — checked on
 * disk (the tree may be stale or the folder not mounted). `exceptPath`
 * is the file about to be created; an existing file there is left to
 * `createFile` to report as a normal "already exists" collision.
 */
async function findExistingHeadersFile(
  dir: string,
  exceptPath: string,
): Promise<string | null> {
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

export const useStore = create<AppState>((set, get) => {
  function tabByPath(path: string): OpenTab | undefined {
    return get().tabs.find((tab) => tab.path === path);
  }

  function patchTab(path: string, patch: Partial<OpenTab>): void {
    set({
      tabs: get().tabs.map((tab) =>
        tab.path === path ? { ...tab, ...patch } : tab,
      ),
    });
  }

  function persistTabs(): void {
    const { tabs, activePath } = get();
    localStorage.setItem(LS_TABS, JSON.stringify(tabs.map((tab) => tab.path)));
    if (activePath) localStorage.setItem(LS_ACTIVE, activePath);
    else localStorage.removeItem(LS_ACTIVE);
  }

  /**
   * Write `history.json` fire-and-forget. The payload is stringified
   * NOW (a later mutation must not mutate an in-flight write) and
   * writes are chained on `saveChain` so they land in mutation order.
   * Disk failures are non-fatal: the next mutation rewrites the full
   * current state.
   */
  let saveChain: Promise<void> = Promise.resolve();
  function persistHistory(entries: HistoryEntry[]): void {
    const text = JSON.stringify(entries);
    saveChain = saveChain
      .then(() => api.saveHistory(text))
      .catch(() => {
        /* next mutation retries with the full current list */
      });
  }

  /** Queue a debounced re-analysis of `path` (request list + diagnostics). */
  function scheduleRefresh(path: string | null): void {
    if (!path) return;
    pendingRefresh.add(path);
    if (refreshTimer) return;
    refreshTimer = setTimeout(() => {
      refreshTimer = null;
      const paths = [...pendingRefresh];
      pendingRefresh.clear();
      for (const p of paths) void refreshNow(p);
    }, 250);
  }

  /** Queue `path` for the optional idle save. With the IDEA-style
   *  default (`auto_save_idle_secs = 0`) this is a no-op: saves happen
   *  on blur, before a run, on close, or via Ctrl+S. */
  function scheduleIdleSave(path: string): void {
    const idleSecs = get().settings?.auto_save_idle_secs ?? 0;
    if (idleSecs <= 0 || isSaveBlocked(path)) return;
    pendingIdleSave.add(path);
    // Every edit restarts the idle window (IDEA's "if idle for N sec").
    if (idleSaveTimer) clearTimeout(idleSaveTimer);
    idleSaveTimer = setTimeout(() => {
      idleSaveTimer = null;
      const paths = [...pendingIdleSave];
      pendingIdleSave.clear();
      for (const p of paths) void saveTab(p);
    }, idleSecs * 1000);
  }

  /** Drop any pending idle save for `path` (explicit save or close). */
  function cancelIdleSave(path: string): void {
    pendingIdleSave.delete(path);
  }

  /** Coalesce env-file watcher events into one environment refresh. */
  function scheduleEnvRefresh(): void {
    if (envRefreshTimer) return;
    envRefreshTimer = setTimeout(() => {
      envRefreshTimer = null;
      void refreshHttpEnvironments();
    }, 250);
  }

  /** Re-parse one tab's buffer: refresh request list and diagnostics. */
  async function refreshNow(path: string): Promise<void> {
    const tab = tabByPath(path);
    if (!tab) return;
    if (tab.kind !== "http") {
      // JSON tabs are validated by Monaco's JSON language service;
      // the .http analyze module would misread JSON as request syntax.
      if (tab.requests.length > 0 || tab.diagnostics.length > 0) {
        patchTab(path, { requests: [], diagnostics: [] });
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
      const diagnostics = await api.diagnostics(
        path,
        tab.content,
        tab.activeEnv,
      );
      patchTab(path, { diagnostics });
    } catch {
      patchTab(path, { diagnostics: [] });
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
        const activeEnv =
          current.activeEnv && environments.includes(current.activeEnv)
            ? current.activeEnv
            : opened.active_environment;
        patchTab(tab.path, { environments, activeEnv });
        // Self-heal the per-file map when the user edits env files.
        rememberActiveEnv(tab.path, activeEnv);
        scheduleRefresh(tab.path);
      } catch {
        // Unreadable file: keep the tab's last known environment list.
      }
    }
  }

  /** Track the newest in-flight write per path so deletion can wait for
   *  it before moving the file to the Recycle Bin. Saves on the same path
   *  are serialized so a focus-loss flush cannot race an explicit Ctrl+S
   *  past the version check. */
  function saveTab(path: string): Promise<SaveResult> {
    const previous = inFlightSaves.get(path);
    const run = (previous ?? Promise.resolve<SaveResult>("clean")).then(() =>
      saveTabInner(path),
    );
    inFlightSaves.set(path, run);
    void run.finally(() => {
      if (inFlightSaves.get(path) === run) inFlightSaves.delete(path);
    });
    return run;
  }

  async function saveTabInner(path: string): Promise<SaveResult> {
    cancelIdleSave(path);
    const tab = tabByPath(path);
    if (!tab) return "closed";
    if (isSaveBlocked(path)) return "blocked";
    if (!tab.dirty) return "clean";
    const written = tab.content;
    const expected = tab.lastDiskContent;
    try {
      const outcome = await api.saveFile(path, written, expected);
      if (outcome.status === "conflict") {
        const current = tabByPath(path);
        if (!current) return "closed";
        enqueueConflict(path, outcome.disk_content);
        return "conflict";
      }
      const current = tabByPath(path);
      if (!current) return "closed";
      patchTab(path, {
        // Edits typed while the write was in flight stay dirty.
        dirty: current.content !== written,
        mergeBase: written,
        lastDiskContent: written,
      });
      if (tab.kind === "env") await refreshHttpEnvironments();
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

  /** Wait for any write already running under `prefixes`. */
  async function awaitAffectedSaves(prefixes: string[]): Promise<void> {
    const pending = [...inFlightSaves.entries()]
      .filter(([path]) => pathsTouchedBy([path], prefixes).length > 0)
      .map(([, promise]) => promise);
    if (pending.length > 0) await Promise.allSettled(pending);
  }

  /** Monotonic id for `pendingFold` requests (see AppState). */
  let foldSeq = 0;

  async function execute(options: {
    name?: string | null;
    index?: number | null;
    all: boolean;
    /**
     * Run outside the active tab (history rerun): supplies the source
     * path/content/environment directly. Without it the run uses the
     * active http tab exactly as before.
     */
    target?: { path: string; content: string; environment: string | null };
  }): Promise<void> {
    const { running, offline } = get();
    if (running) return;
    const target = options.target;
    const tab = activeTab(get());
    if (!target && (!tab || tab.kind !== "http")) return;
    // Simulated offline (status bar): fail fast before any backend I/O.
    if (offline) {
      notify({
        level: "error",
        title: i18n.t("store.offlineTitle"),
        detail: i18n.t("store.offlineDetail"),
        source: i18n.t("source.run"),
      });
      return;
    }
    const path = target ? target.path : tab!.path;
    let content = target ? target.content : tab!.content;
    const environment = target ? target.environment : tab!.activeEnv;
    set({ running: true });
    try {
      // IDEA saves before running. The run itself uses the buffer, but a
      // conflict here must be resolved before we send stale content.
      if (!target) {
        const beforeSave = tabByPath(path);
        if (beforeSave?.dirty) {
          const saved = await saveTab(path);
          if (!isSavedResult(saved)) return;
        }
        const afterSave = tabByPath(path);
        if (!afterSave) return;
        content = afterSave.content;
      }
      const outcome = await api.run({
        path,
        content,
        name: options.name ?? null,
        index: options.index ?? null,
        all: options.all,
        environment,
        roots: [...get().workspaceRoots],
      });
      const { results, error, pending_logs, pending_traces } = outcome;
      if (error) {
        // Structured failure: notify from the DTO (no string parsing)
        // and keep the failed phase's buffered console output visible
        // in the script console instead of losing it with the error.
        notify({
          level: "error",
          title:
            error.kind === "interceptor"
              ? i18n.t("store.interceptorErrorTitle")
              : i18n.t("store.requestFailedTitle"),
          detail: describeRunError(error),
          source: i18n.t("source.run"),
        });
        get().openScriptConsole({
          title: basename(path),
          ranAt: Date.now(),
          logs: pending_logs,
          traces: pending_traces,
          error,
          durationMs: null,
        });
        // `run_all` may have completed requests before the failure —
        // surface them on the tab like a successful batch would.
        if (results.length > 0 && tabByPath(path)) {
          patchTab(path, { results });
        }
        return;
      }
      // Results belong to the tab that initiated the run, even when the
      // user switched tabs while the request was in flight.
      if (tabByPath(path)) patchTab(path, { results });
      // Script output goes to the console tool window (never auto-
      // opened; a hidden window shows the stripe dot instead). Runs
      // with no console lines/traces leave the previous payload alone.
      const runs = consoleRunsFromResults(results);
      if (hasConsoleOutput(runs)) {
        get().setScriptConsole({
          title: basename(path),
          ranAt: Date.now(),
          logs: [],
          traces: [],
          error: null,
          durationMs: null,
          runs,
        });
      }
      // Record auto-saved bodies as `<>` references under their request
      // blocks. The buffer is authoritative, so the edit goes through
      // patchTab + the optional idle save — never straight to disk.
      const refs = collectResponseRefs(results);
      if (refs.length > 0) {
        const current = tabByPath(path);
        if (current && current.kind === "http" && current.content === content) {
          const { content: next, foldLines } = insertResponseRefs(current.content, refs);
          if (next !== current.content) {
            patchTab(path, { content: next, dirty: true });
            scheduleIdleSave(path);
            // Ask the editor to fold the touched `<>` groups once it
            // has applied `next` (Monaco's own auto-fold only runs
            // once per model, on open).
            if (foldLines.length > 0) {
              set({
                pendingFold: {
                  path,
                  lines: foldLines,
                  seq: ++foldSeq,
                  content: next,
                },
              });
            }
          }
        } else if (current) {
          // Edited while the run was in flight: line numbers no longer
          // match the buffer, so skip rather than insert at a wrong spot.
          notify({
            level: "info",
            title: i18n.t("store.skippedRefsTitle"),
            detail: i18n.t("store.skippedRefsDetail"),
            source: i18n.t("source.run"),
          });
        }
        // Tab closed mid-flight → silently skip.
      }
      // Output failures never fail the run; report one warning per batch
      // (the response itself is in the Exchange/History panels).
      const saveErrors = [
        ...new Set(
          results
            .map((result) => result.auto_save_error)
            .filter((error): error is string => Boolean(error)),
        ),
      ];
      if (saveErrors.length > 0) {
        const shown = saveErrors.slice(0, 3).join("\n");
        notify({
          level: "warning",
          title: i18n.t("store.autoSaveFailedTitle"),
          detail:
            saveErrors.length > 3
              ? `${shown}\n… (+${saveErrors.length - 3})`
              : shown,
          source: i18n.t("source.run"),
        });
      }
      // New bodies may not have produced a new `<>` line (same-second
      // rerun); index them now so the click target is available before
      // the debounced refresh lands.
      if (
        results.some((result) => result.auto_saved) &&
        get().activePath === path
      ) {
        void refreshResponseRefIndex();
      }
      // Record into the global history (one row per request block: a
      // `###` name, else method+URL as sent) and point the
      // Request/Response panels at this batch.
      const { next, selectedId } = upsertHistory(
        get().history,
        path,
        basename(path),
        results,
      );
      set({ history: next, selectedHistoryId: selectedId });
      persistHistory(next);
      // `>>` files and session values may have changed; re-analyze.
      scheduleRefresh(path);
    } catch (error) {
      // Backend/IPC failures (bad input, command panics). Script
      // errors travel structured inside the outcome instead.
      notify({
        level: "error",
        title: i18n.t("store.requestFailedTitle"),
        detail: String(error),
        source: i18n.t("source.run"),
      });
    } finally {
      set({ running: false });
    }
  }

  /** Append `state` to the console entries and reveal the window. */
  function openScriptConsole(state: ScriptConsoleState): void {
    set({
      scriptConsole: appendConsoleEntry(get().scriptConsole, state),
      scriptConsoleUnread: false,
    });
    const layout = useLayout.getState();
    if (!layout.visible.console) layout.toggleTool("console");
  }

  /** Append `state` to the console entries without revealing the
   *  window (IDEA Run-window convention: the window keeps its
   *  visibility, a hidden one grows a dot badge instead of popping
   *  open). */
  function setScriptConsole(state: ScriptConsoleState): void {
    set({
      scriptConsole: appendConsoleEntry(get().scriptConsole, state),
      scriptConsoleUnread: !useLayout.getState().visible.console,
    });
  }

  /** Run the active interceptor tab's script standalone: save the
   *  buffer, execute the on-disk file's hooks against the
   *  same-directory `.http` context when one is open (else a
   *  synthetic request), and land the payload in the script console. */
  async function runScript(): Promise<void> {
    const tab = activeTab(get());
    if (!tab || tab.kind !== "interceptor" || get().running) return;
    if (get().offline) {
      notify({
        level: "error",
        title: i18n.t("store.offlineTitle"),
        detail: i18n.t("store.offlineDetail"),
        source: i18n.t("source.run"),
      });
      return;
    }
    set({ running: true });
    try {
      // The preview loads the file from disk (module loader reads
      // paths) — save first so the buffer's edits are the ones run.
      if (tab.dirty) {
        const saved = await saveTab(tab.path);
        if (!isSavedResult(saved)) return;
      }
      const fresh = tabByPath(tab.path);
      if (!fresh) return;
      // Interceptors sit beside the `.http` files they serve — pair
      // with an open sibling tab (saved first: the backend reads
      // disk) so hooks see real variables and the selected request.
      const sibling = get().tabs.find(
        (t) =>
          t.kind === "http" && samePath(parentDir(t.path), parentDir(fresh.path)),
      );
      if (sibling?.dirty) {
        const saved = await saveTab(sibling.path);
        if (!isSavedResult(saved)) return;
      }
      const context = sibling ? tabByPath(sibling.path) : undefined;
      const index = context?.selectedIndex ?? null;
      const report = await api.runScript({
        scriptPath: fresh.path,
        httpPath: context?.path ?? null,
        requestName:
          context && index != null
            ? (context.requests[index]?.name ?? null)
            : null,
        requestIndex: context ? index : null,
        environment: context?.activeEnv ?? null,
        syntheticResponse: true,
        roots: [...get().workspaceRoots],
      });
      openScriptConsole({
        title: fresh.fileName,
        ranAt: Date.now(),
        logs: report.logs,
        traces: report.traces,
        error: report.error,
        durationMs: report.duration_ms,
      });
      if (report.error) {
        notify({
          level: "error",
          title: i18n.t("store.interceptorErrorTitle"),
          detail: describeRunError(report.error),
          source: i18n.t("source.run"),
        });
      }
    } catch (error) {
      notify({
        level: "error",
        title: i18n.t("store.requestFailedTitle"),
        detail: String(error),
        source: i18n.t("source.run"),
      });
    } finally {
      set({ running: false });
    }
  }

  /**
   * Single-flight full tree scan. A scan requested while another is
   * running is coalesced into one rerun with the latest roots; results
   * whose root snapshot or sequence is stale are discarded.
   */
  async function rescan(options: { silent?: boolean } = {}): Promise<void> {
    if (scanBusy) {
      scanQueued = {
        silent: (scanQueued?.silent ?? true) && (options.silent ?? false),
      };
      return;
    }
    scanBusy = true;
    let next: { silent: boolean } | null = { silent: options.silent ?? false };
    try {
      while (next) {
        const { silent } = next;
        next = null;
        const seq = ++scanSeq;
        const roots = get().workspaceRoots;
        if (roots.length === 0) {
          set({ workspace: [] });
        } else {
          try {
            bumpDebug("scans");
            const workspace = await api.scanWorkspace(roots);
            if (seq === scanSeq && get().workspaceRoots === roots) {
              set({ workspace });
            }
          } catch (error) {
            if (seq === scanSeq) {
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
        if (scanQueued) {
          next = scanQueued;
          scanQueued = null;
        }
      }
    } finally {
      scanBusy = false;
    }
  }

  function warnWatcherFailure(
    failures: { path: string; error: string }[],
  ): void {
    if (watchWarned) return;
    watchWarned = true;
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
    watchChain = watchChain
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

  /** Coalesce watcher/focus events into one silent rescan. */
  function scheduleWorkspaceRefresh(): void {
    if (workspaceRefreshTimer) return;
    workspaceRefreshTimer = setTimeout(() => {
      workspaceRefreshTimer = null;
      void rescan({ silent: true });
    }, 200);
  }

  /**
   * Drop every tab under `prefixes` without prompting. The delete
   * confirmation already warned about unsaved edits.
   */
  function forceCloseTabsUnder(prefixes: string[]): void {
    if (prefixes.length === 0) return;
    const affected = (path: string) =>
      prefixes.some((prefix) => isPathWithin(path, prefix));
    const oldTabs = get().tabs;
    const remaining = oldTabs.filter((tab) => !affected(tab.path));
    if (remaining.length === oldTabs.length) return;

    for (const tab of oldTabs) {
      if (!affected(tab.path)) continue;
      cancelIdleSave(tab.path);
      pendingIdleSave.delete(tab.path);
      pendingRefresh.delete(tab.path);
      missingNotified.delete(normalizePath(tab.path));
      rememberActiveEnv(tab.path, null);
    }

    const reveal = get().pendingReveal;
    const fold = get().pendingFold;
    let activePath = get().activePath;
    if (activePath && affected(activePath)) {
      const closedIndex = oldTabs.findIndex((tab) => tab.path === activePath);
      activePath =
        remaining[Math.min(closedIndex, remaining.length - 1)]?.path ?? null;
    }
    set({
      tabs: remaining,
      activePath,
      pendingReveal: reveal && affected(reveal.path) ? null : reveal,
      pendingFold: fold && affected(fold.path) ? null : fold,
      conflicts: get().conflicts.filter(
        (conflict) => !affected(conflict.path),
      ),
    });
    persistTabs();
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
        detail: undoable
          ? i18n.t("workspace.undoHint")
          : i18n.t("workspace.undoUnavailable"),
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

  // ── External disk changes / conflict queue ───────────────────────────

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
    const tab = tabByPath(path);
    if (!tab) return;
    cancelIdleSave(path);
    const info = conflictMergeInfo(tab, disk);
    const existing = get().conflicts.find((conflict) =>
      samePath(conflict.path, path),
    );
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
        samePath(conflict.path, path)
          ? { ...conflict, ...patch }
          : conflict,
      ),
    });
  }

  function removeConflict(path: string): void {
    const next = get().conflicts.filter(
      (conflict) => !samePath(conflict.path, path),
    );
    if (next.length !== get().conflicts.length) set({ conflicts: next });
  }

  /** External deletion: a dirty tab asks how to proceed; a clean one
   *  stays open with a single warning (saving later recreates it). */
  function handleMissing(path: string): void {
    const tab = tabByPath(path);
    if (!tab) return;
    if (tab.dirty) {
      enqueueConflict(path, null);
      return;
    }
    patchTab(path, { lastDiskContent: null });
    const key = normalizePath(path);
    if (missingNotified.has(key)) return;
    missingNotified.add(key);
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
    diskBusyPaths.add(key);
    try {
      await applyDiskContentInner(path, disk);
    } finally {
      diskBusyPaths.delete(key);
    }
  }

  async function applyDiskContentInner(
    path: string,
    disk: string,
  ): Promise<void> {
    const tab = tabByPath(path);
    if (!tab) return;
    let actual = disk;
    let requests = tab.requests;
    let environments = tab.environments;
    let activeEnv = tab.activeEnv;
    if (tab.kind === "http" || tab.kind === "env") {
      try {
        const opened = await api.openFile(path);
        const current = tabByPath(path);
        if (!current) return;
        // The file may have changed again between read_file and open_file.
        actual = opened.content;
        if (tab.kind === "http") requests = opened.requests;
        environments = opened.environments;
        activeEnv =
          current.activeEnv && opened.environments.includes(current.activeEnv)
            ? current.activeEnv
            : opened.active_environment;
        rememberActiveEnv(path, activeEnv);
      } catch (error) {
        // Metadata refresh failed; a content-only reload is still useful.
        console.warn("could not refresh file metadata", error);
      }
    }
    const current = tabByPath(path);
    if (!current) return;
    const selectedIndex =
      current.kind === "http"
        ? requests.length === 0
          ? null
          : current.selectedIndex !== null &&
              current.selectedIndex < requests.length
            ? current.selectedIndex
            : 0
        : current.selectedIndex;
    patchTab(path, {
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
    missingNotified.delete(normalizePath(path));
    scheduleRefresh(path);
    if (current.kind === "env") await refreshHttpEnvironments();
  }

  /** One disk check for one tab; classification is in externalChange.ts. */
  async function checkExternalTabOnce(path: string): Promise<void> {
    if (isRecentlyDeleted(path)) return;
    const tab = tabByPath(path);
    if (!tab) return;
    if (isSaveBlocked(path)) return;
    // A save may be writing this path; its promise updates the snapshot
    // before resolving, so waiting avoids reading a stale/partial file.
    const pending = inFlightSaves.get(path);
    if (pending) await pending.catch(() => undefined);
    if (!tabByPath(path)) return;
    if (isSaveBlocked(path)) return;

    let disk: string | null;
    try {
      disk = await api.readFile(path);
    } catch (error) {
      // Transient (network share, lock): retry on the next event/focus.
      console.warn("external change check failed", error);
      return;
    }
    const current = tabByPath(path);
    if (!current) return;
    if (isSaveBlocked(path)) return;
    if (disk !== null) missingNotified.delete(normalizePath(path));

    switch (classifyExternalChange(current, disk)) {
      case "ignore":
        return;
      case "missing":
        handleMissing(path);
        return;
      case "adopt":
        patchTab(path, {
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
    if (externalChecksBusy.has(path)) {
      externalRecheck.add(path);
      return;
    }
    externalChecksBusy.add(path);
    try {
      do {
        externalRecheck.delete(path);
        await checkExternalTabOnce(path);
      } while (externalRecheck.has(path));
    } finally {
      externalChecksBusy.delete(path);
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
    if (closingFlush) return closingFlush;
    const run = (async () => {
      for (let attempt = 0; attempt < 3; attempt++) {
        if (!get().tabs.some((tab) => tab.dirty)) break;
        if (!(await saveAllDirty())) return false;
      }
      return get().conflicts.length === 0
        && !get().tabs.some((tab) => tab.dirty);
    })();
    closingFlush = run;
    try {
      return await run;
    } finally {
      if (closingFlush === run) closingFlush = null;
    }
  }

  /** Remove a tab without the dirty prompt (conflict close / batch close). */
  function removeTab(path: string): void {
    const oldTabs = get().tabs;
    const closedIndex = oldTabs.findIndex((tab) => samePath(tab.path, path));
    if (closedIndex < 0) return;
    const tab = oldTabs[closedIndex]!;
    cancelIdleSave(tab.path);
    pendingIdleSave.delete(tab.path);
    pendingRefresh.delete(tab.path);
    rememberActiveEnv(tab.path, null);
    const remaining = oldTabs.filter((_, index) => index !== closedIndex);
    let activePath = get().activePath;
    if (activePath === tab.path) {
      activePath =
        remaining[Math.min(closedIndex, remaining.length - 1)]?.path ?? null;
    }
    set({
      tabs: remaining,
      activePath,
      conflicts: get().conflicts.filter(
        (conflict) => !samePath(conflict.path, tab.path),
      ),
    });
    persistTabs();
    // Drop the closed file from the editor layout; an emptied window is
    // folded away by the workspace's own normalization.
    workspaceBridge.closeTab(tab.path);
  }

  async function reloadConflict(path: string): Promise<void> {
    const conflict = get().conflicts.find((entry) =>
      samePath(entry.path, path),
    );
    const tab = tabByPath(path);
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
    const conflict = get().conflicts.find((entry) =>
      samePath(entry.path, path),
    );
    if (!conflict) return;
    // Accept the observed disk version as the save expectation: the next
    // protected save may deliberately overwrite it with the buffer.
    patchTab(path, { lastDiskContent: conflict.diskContent });
    removeConflict(path);
    scheduleIdleSave(path);
    void checkExternalTab(path);
  }

  function closeConflict(path: string): void {
    removeConflict(path);
    removeTab(path);
  }

  async function applyMerged(
    path: string,
    merged: string,
  ): Promise<MergeApplyResult> {
    const conflict = get().conflicts.find((entry) =>
      samePath(entry.path, path),
    );
    const tab = tabByPath(path);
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
    diskBusyPaths.add(key);
    try {
      return await writeMerged(path, merged, conflict);
    } finally {
      diskBusyPaths.delete(key);
    }
  }

  async function writeMerged(
    path: string,
    merged: string,
    conflict: FileConflict,
  ): Promise<MergeApplyResult> {
    cancelIdleSave(path);
    patchTab(path, { content: merged, dirty: true });
    scheduleRefresh(path);
    try {
      const outcome = await api.saveFile(
        path,
        merged,
        conflict.diskContent,
      );
      if (outcome.status === "conflict") {
        const current = tabByPath(path);
        if (current) {
          updateConflict(path, {
            diskContent: outcome.disk_content,
            bufferContent: current.content,
            ...conflictMergeInfo(current, outcome.disk_content),
          });
        }
        return "disk-changed";
      }
      const current = tabByPath(path);
      if (current) {
        patchTab(path, {
          dirty: false,
          mergeBase: merged,
          lastDiskContent: merged,
        });
      }
      missingNotified.delete(normalizePath(path));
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

  /**
   * Rebuild the `<>` filename → path map for the active `.http` tab.
   * The backend searches every configured output directory (the output
   * toggle does not matter: old references stay jumpable). Sequence-
   * guarded so a slow response can never overwrite a newer tab's map.
   */
  let responseIndexSeq = 0;

  async function refreshResponseRefIndex(): Promise<void> {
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
  }

  return {
    tabs: [],
    activePath: null,
    treeSelectRequest: null,
    running: false,
    pendingReveal: null,
    scriptConsole: [],
    scriptConsoleUnread: false,
    pendingFold: null,
    cursor: { line: 1, column: 1 },
    formatter: null,
    settingsSave: null,
    workspaceRoots: [],
    workspace: [],
    responseRefIndex: {},
    settings: null,
    settingsOpen: false,
    settingsActive: false,
    settingsCategory: "general",
    settingsDirty: false,
    offline: false,
    history: [],
    selectedHistoryId: null,
    conflicts: [],

    handleFileChanges(paths) {
      const tabs = get().tabs;
      const checks = new Set<string>();
      for (const changed of paths) {
        if (isRecentlyDeleted(changed)) continue;
        for (const tab of tabs) {
          // A directory removal/rename event also affects tabs below it.
          if (samePath(tab.path, changed) || isPathWithin(tab.path, changed)) {
            checks.add(tab.path);
          }
        }
        if (isEnvPath(changed)) scheduleEnvRefresh();
      }
      for (const path of checks) void checkExternalTab(path);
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

    setSettings(settings) {
      set({ settings });
    },
    async commitSkin(skin) {
      // Merge into the SAVED snapshot (not the dialog draft): like the
      // probe URL, this field commits on click without dragging other
      // unsaved edits to disk.
      const saved = get().settings;
      if (!saved) return;
      applySkin(skin);
      if (saved.skin === skin) return;
      try {
        const next = { ...saved, skin };
        await api.saveSettings(next);
        set({ settings: next });
      } catch (error) {
        notify({
          level: "error",
          title: i18n.t("store.settingsSaveFailedTitle"),
          detail: String(error),
          source: i18n.t("source.settings"),
        });
      }
    },
    openSettings(category) {
      // Reopening an already-open tab keeps its draft and last
      // category; an explicit category (status-bar proxy, a future
      // deep link) routes the existing view instead of resetting it.
      set({
        settingsOpen: true,
        settingsActive: true,
        settingsCategory: category ?? get().settingsCategory,
      });
      // Settings is a regular, draggable tab now: add it to the focused
      // window (or focus it when it is already open).
      workspaceBridge.addSettingsTab(i18n.t("settings.title"));
    },
    closeSettings() {
      set({
        settingsOpen: false,
        settingsActive: false,
        settingsDirty: false,
      });
      workspaceBridge.closeTab(SETTINGS_TAB_ID);
    },
    activateSettings() {
      if (!get().settingsOpen) return;
      set({ settingsActive: true });
      workspaceBridge.selectTab(SETTINGS_TAB_ID);
    },
    async requestCloseSettings() {
      if (get().settingsDirty) {
        let confirmed = true;
        try {
          confirmed = await ask(i18n.t("store.closeSettingsMessage"), {
            title: i18n.t("store.closeSettingsTitle"),
            kind: "warning",
            okLabel: i18n.t("store.closeSettingsDiscard"),
            cancelLabel: i18n.t("common.cancel"),
          });
        } catch {
          // No dialog backend (browser/mock): closing is the only
          // sensible outcome, same as the pre-tab close button.
        }
        if (!confirmed) return;
      }
      get().closeSettings();
    },
    setSettingsCategory(category) {
      set({ settingsCategory: category });
    },
    setSettingsDirty(dirty) {
      if (get().settingsDirty !== dirty) set({ settingsDirty: dirty });
    },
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
    selectInTree(path) {
      set({
        treeSelectRequest: {
          path,
          seq: (get().treeSelectRequest?.seq ?? 0) + 1,
        },
      });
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
        // Apply persisted editor colors before any editor mounts.
        applyHttpTheme(settings.editor_colors);
        // settings.toml is the source of truth over localStorage.
        applySkin(settings.skin);
        const osLocale =
          settings.language === "auto"
            ? await api.systemLocale().catch(() => null)
            : null;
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
              const legacy = parsed.filter(
                (r): r is string => typeof r === "string",
              );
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
            paths = parsed.filter(
              (p): p is string => typeof p === "string",
            );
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
          remembered && paths.includes(remembered)
            ? remembered
            : paths[paths.length - 1];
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

    async openPath(path) {
      const existing = tabByPath(path);
      if (existing) {
        get().activateTab(path);
        return;
      }
      // Double-click (or two rapid activations) can re-enter before the
      // first `openFile` resolves; without this guard both calls pass
      // the existence check above and append the same file twice.
      if (openingPaths.has(path)) return;
      openingPaths.add(path);
      try {
        const opened = await api.openFile(path);
        // The file was moved to the Recycle Bin while the read was in
        // flight — do not resurrect it as a tab.
        if (isRecentlyDeleted(opened.path)) return;
        // A previously closed tab may have left a stale Monaco model
        // (discarded edits, on-disk changes) — drop it so the fresh
        // buffer from disk wins and undo cannot resurrect old content.
        monaco.editor.getModel(monaco.Uri.parse(opened.path))?.dispose();

        const kind: FileKind = kindForPath(opened.path);
        const tab: OpenTab = {
          path: opened.path,
          fileName: basename(opened.path),
          kind,
          content: opened.content,
          dirty: false,
          mergeBase: opened.content,
          lastDiskContent: opened.content,
          requests: kind === "http" ? opened.requests : [],
          selectedIndex:
            kind === "http" && opened.requests.length > 0 ? 0 : null,
          environments:
            kind === "http" || kind === "env" ? opened.environments : [],
          // Remembered per-file choice wins over the backend auto-select;
          // a stale name (env removed from the file) falls back to it.
          activeEnv:
            kind === "http" || kind === "env"
              ? envByFile[opened.path] &&
                opened.environments.includes(envByFile[opened.path])
                ? envByFile[opened.path]
                : opened.active_environment
              : null,
          diagnostics: [],
          results: [],
        };
        set({
          tabs: [...get().tabs, tab],
          activePath: tab.path,
          // A newly opened file is what the user is looking at now;
          // Settings stays in the strip but gives up the surface.
          settingsActive: false,
        });
        missingNotified.delete(normalizePath(opened.path));
        persistTabs();
        // The file joins the focused editor window (the workspace
        // selects the new tab).
        workspaceBridge.addTab(tab.path, tab.fileName);
        scheduleRefresh(tab.path);
      } catch (error) {
        notify({
          level: "error",
          title: i18n.t("store.openFailedTitle"),
          detail: `${basename(path)} — ${String(error)}`,
          source: i18n.t("source.open"),
        });
      } finally {
        openingPaths.delete(path);
      }
    },

    activateTab(path) {
      // Clicking the already-active file still means "show the file"
      // when the Settings view is currently on top.
      if (get().activePath === path && !get().settingsActive) return;
      if (!tabByPath(path)) return;
      set({ activePath: path, settingsActive: false });
      // The file may live in another split window: focus that window so
      // the visible editor and the active file never disagree.
      workspaceBridge.selectTab(path);
      persistTabs();
      scheduleRefresh(path);
    },

    async closeTab(path) {
      const tab = tabByPath(path);
      if (!tab) return;
      // Hold idle/blur saves while the dialog decides; otherwise a
      // background save could land mid-dialog and make "Discard" lie.
      cancelIdleSave(path);
      const key = normalizePath(path);
      suspendedSavePaths.add(key);
      try {
        if (tab.dirty) {
          const choice = await message(
            i18n.t("store.closeTabMessage", { file: tab.fileName }),
            {
              title: i18n.t("store.closeTabTitle"),
              kind: "warning",
              buttons: {
                yes: i18n.t("store.closeTabSave"),
                no: i18n.t("store.closeTabDiscard"),
                cancel: i18n.t("store.closeTabCancel"),
              },
            },
          );
          if (choice !== "Save" && choice !== "Discard") {
            // Cancelled: resume the normal idle-save cadence.
            if (tabByPath(path)?.dirty) scheduleIdleSave(path);
            return;
          }
          if (choice === "Save") {
            const saved = await saveTab(path);
            if (!isSavedResult(saved) || tabByPath(path)?.dirty) return;
          }
        }
      } finally {
        suspendedSavePaths.delete(key);
      }
      removeTab(path);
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
      const merged = mergeImportEnvironment(
        existing,
        envName.trim() || "imported",
        variables,
      );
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
      const failure = await get().createNewFile(
        "env",
        dir,
        "http-client.env.json",
      );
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

    async addFolder() {
      try {
        const roots = await api.pickWorkspaceRoot(
          i18n.t("store.addFolderDialogTitle"),
        );
        if (!roots) return;
        applyRoots(roots);
        await rescan();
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
        applyRoots(roots);
        await rescan();
      } catch (error) {
        notify({
          level: "error",
          title: i18n.t("store.removeFolderFailedTitle"),
          detail: String(error),
          source: i18n.t("source.workspace"),
        });
      }
    },

    rescanWorkspace: rescan,
    refreshResponseRefIndex,

    scheduleWorkspaceRefresh,

    async deleteWorkspacePaths(rawPaths) {
      const paths = topmostPaths(rawPaths);
      if (paths.length === 0) {
        throw new Error(i18n.t("workspace.nothingToDelete"));
      }
      const roots = [...get().workspaceRoots];
      const affectedTabs = get().tabs.filter(
        (tab) => pathsTouchedBy([tab.path], paths).length > 0,
      );
      const previousBlocked = autoSaveBlocked;
      // Bar both scheduled and already-running autosaves until the
      // trash operation finishes: save_file creates missing files.
      autoSaveBlocked = [...previousBlocked, ...paths];
      // Close the in-flight `openPath` window before the IPC round-trip;
      // failed paths are released again below.
      markRecentlyDeleted(paths);
      for (const tab of affectedTabs) cancelIdleSave(tab.path);
      try {
        await awaitAffectedSaves(paths);
        const outcome = await api.deletePaths(paths, roots);
        const deletedPaths = outcome.deleted.map((entry) => entry.path);
        const deletedSet = new Set(deletedPaths);
        clearRecentlyDeleted(paths.filter((path) => !deletedSet.has(path)));
        if (deletedPaths.length > 0) {
          forceCloseTabsUnder(deletedPaths);
          const remainingRoots = get().workspaceRoots.filter(
            (root) =>
              !outcome.removed_roots.some((removed) =>
                samePath(root, removed),
              ),
          );
          if (remainingRoots.length !== get().workspaceRoots.length) {
            applyRoots(remainingRoots);
          }
          lastUndoRestored = [];
          await rescan({ silent: true });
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
        autoSaveBlocked = previousBlocked;
        for (const tab of get().tabs) {
          if (
            tab.dirty &&
            pathsTouchedBy([tab.path], paths).length > 0 &&
            !isAutoSaveBlocked(tab.path)
          ) {
            scheduleIdleSave(tab.path);
          }
        }
      }
    },

    async undoWorkspaceDelete() {
      try {
        const outcome = await api.undoDelete();
        if (!outcome) return null;
        clearRecentlyDeleted(outcome.restored);
        if (outcome.restored_roots.length > 0) {
          const roots = [...get().workspaceRoots];
          for (const root of outcome.restored_roots) {
            if (!roots.some((existing) => samePath(existing, root))) {
              roots.push(root);
            }
          }
          applyRoots(roots);
        }
        lastUndoRestored = outcome.restored;
        await rescan({ silent: true });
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
      const prefixes = [...lastUndoRestored];
      const dirty = get().tabs.filter(
        (tab) =>
          tab.dirty && pathsTouchedBy([tab.path], prefixes).length > 0,
      );
      if (dirty.length > 0) {
        // Re-tashing now would silently drop edits made after the undo.
        notify({
          level: "warning",
          title: i18n.t("workspace.redoCanceledTitle"),
          detail: i18n.t("workspace.redoCanceledDetail", {
            name: dirty[0].fileName,
          }),
          source: i18n.t("source.workspace"),
        });
        return null;
      }
      const previousBlocked = autoSaveBlocked;
      autoSaveBlocked = [...previousBlocked, ...prefixes];
      markRecentlyDeleted(prefixes);
      for (const tab of get().tabs) {
        if (pathsTouchedBy([tab.path], prefixes).length > 0) {
          cancelIdleSave(tab.path);
        }
      }
      try {
        await awaitAffectedSaves(prefixes);
        const outcome = await api.redoDelete(get().workspaceRoots);
        if (!outcome) {
          clearRecentlyDeleted(prefixes);
          return null;
        }
        const deletedPaths = outcome.deleted.map((entry) => entry.path);
        const deletedSet = new Set(deletedPaths);
        clearRecentlyDeleted(prefixes.filter((path) => !deletedSet.has(path)));
        if (deletedPaths.length > 0) {
          forceCloseTabsUnder(deletedPaths);
          const remainingRoots = get().workspaceRoots.filter(
            (root) =>
              !outcome.removed_roots.some((removed) =>
                samePath(root, removed),
              ),
          );
          if (remainingRoots.length !== get().workspaceRoots.length) {
            applyRoots(remainingRoots);
          }
          lastUndoRestored = [];
          await rescan({ silent: true });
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
        autoSaveBlocked = previousBlocked;
        for (const tab of get().tabs) {
          if (
            tab.dirty &&
            pathsTouchedBy([tab.path], prefixes).length > 0 &&
            !isAutoSaveBlocked(tab.path)
          ) {
            scheduleIdleSave(tab.path);
          }
        }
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

    selectHistory(id) {
      if (!get().history.some((entry) => entry.id === id)) return;
      set({ selectedHistoryId: id });
    },

    deleteHistory(id) {
      const next = get().history.filter((entry) => entry.id !== id);
      set({
        history: next,
        selectedHistoryId:
          get().selectedHistoryId === id ? null : get().selectedHistoryId,
      });
      persistHistory(next);
    },

    setActiveEnv(env, path = get().activePath ?? undefined) {
      if (!path) return;
      patchTab(path, { activeEnv: env });
      rememberActiveEnv(path, env);
      scheduleRefresh(path);
    },

    runSelected() {
      const tab = activeTab(get());
      if (!tab || tab.kind !== "http") return Promise.resolve();
      if (tab.selectedIndex == null) {
        return execute({ all: false });
      }
      const selected = tab.requests[tab.selectedIndex];
      return selected
        ? execute({ index: selected.index, all: false })
        : execute({ all: false });
    },

    runAll() {
      return execute({ all: true });
    },

    openScriptConsole,
    setScriptConsole,

    clearScriptConsole() {
      set({ scriptConsole: [], scriptConsoleUnread: false });
    },

    markScriptConsoleRead() {
      if (!get().scriptConsoleUnread) return;
      set({ scriptConsoleUnread: false });
    },

    runScript,

    async rerunHistory(id) {
      const { running, offline, history } = get();
      if (running) return;
      // Fail fast before any backend I/O (same message as execute()).
      if (offline) {
        notify({
          level: "error",
          title: i18n.t("store.offlineTitle"),
          detail: i18n.t("store.offlineDetail"),
          source: i18n.t("source.run"),
        });
        return;
      }
      const entry = history.find((h) => h.id === id);
      if (!entry) return;
      const request = entry.result.request;

      // Re-read the source file: variables re-resolve against the
      // current environment and interceptors run — unlike a wire-truth
      // replay of the (possibly stale) recorded request.
      const openTab = get().tabs.find((t) => t.path === entry.path);
      let content: string;
      let environment: string | null;
      if (openTab && openTab.kind === "http") {
        content = openTab.content;
        environment = openTab.activeEnv;
      } else {
        try {
          const opened = await api.openFile(entry.path);
          content = opened.content;
          environment = entry.result.selected_environment;
        } catch (error) {
          notify({
            level: "error",
            title: i18n.t("store.sourceUnreadableTitle"),
            detail: String(error),
            source: i18n.t("source.run"),
          });
          return;
        }
      }

      // Re-parse the content about to run (an open tab's request list
      // may lag behind edits), then locate the recorded request in it
      // by the same rule that keys history entries.
      let summaries: RequestSummary[];
      try {
        summaries = await api.listRequests(entry.path, content);
      } catch {
        summaries = [];
      }
      const match = locateHistoryRequest(summaries, request);
      if (!match) {
        notify({
          level: "error",
          title: i18n.t("store.requestNotFoundTitle"),
          // Named blocks are identified by their name; only unnamed
          // ones are best described by what they send.
          detail: request.name || `${request.method} ${request.url}`,
          source: i18n.t("source.run"),
        });
        return;
      }
      await execute({
        index: match.index,
        all: false,
        target: { path: entry.path, content, environment },
      });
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
        pendingFold: { path, lines, seq: ++foldSeq, content },
      });
    },

    setCursor(line, column) {
      set({ cursor: { line, column } });
    },

    registerFormatter(formatter) {
      set({ formatter });
    },

    registerSettingsSave(save) {
      set({ settingsSave: save });
    },
  };
});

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
  if (
    !pathChanged &&
    !rootsChanged &&
    !settingsChanged &&
    state.tabs === prev.tabs
  ) {
    return;
  }
  const tab = activeTab(state);
  const isHttp = tab?.kind === "http";
  const outputKey = settingsChanged
    ? outputSettingsKey(state.settings)
    : refIndexOutputKey;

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
    isHttp && tab && contentChanged
      ? responseRefSignature(tab.content)
      : refIndexSignature;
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
  (window as unknown as { __httpcStore?: typeof useStore }).__httpcStore =
    useStore;
}
