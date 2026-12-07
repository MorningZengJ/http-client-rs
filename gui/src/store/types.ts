import type { ScriptConsoleEntry } from "../consolePayload";
import type { FileKind } from "../editor/fileLanguage";
import type { StreamSession } from "../streamPayload";
import type {
  AppSettings,
  DeleteOutcome,
  Diagnostic,
  HistoryEntry,
  InheritedHeadersBlock,
  RedoOutcome,
  RequestSummary,
  RunResult,
  SkinKind,
  StreamEventDto,
  UndoOutcome,
  WorkspaceNode,
} from "../types";

export type { FileKind };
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
  /** Headers directory rules contribute to this `.http` buffer, grouped
   *  per request block. Empty for every other tab kind. */
  inheritedHeaders: InheritedHeadersBlock[];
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
   * Live/recent SSE, NDJSON, WebSocket and GraphQL-over-WebSocket
   * connections, oldest first. Fed by the backend's `stream-event`
   * events and only cleared by the Stream panel; messages persist for
   * the app's lifetime so a finished connection stays inspectable.
   */
  streamSessions: StreamSession[];
  /** Session selected in the Stream panel; null before the first one. */
  activeStreamId: number | null;
  /** A stream event arrived while the Stream panel was hidden. */
  streamUnread: boolean;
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
  createNewFile: (kind: NewFileKind, dir: string, fileName: string) => Promise<string | null>;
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
  runAll: (iterate?: string) => Promise<void>;
  /** Append a payload to the script console (revealing the window). */
  openScriptConsole: (state: ScriptConsoleState) => void;
  /** Append a payload to the script console without revealing the
   *  window; marks it unread when hidden (stripe dot badge). */
  setScriptConsole: (state: ScriptConsoleState) => void;
  /** Drop every console entry (the console's clear button). */
  clearScriptConsole: () => void;
  /** Clear the console unread flag once the panel is on screen. */
  markScriptConsoleRead: () => void;
  /** Apply one `stream-event` from the Tauri backend. */
  applyStreamEvent: (event: StreamEventDto) => void;
  /** Select a live/recent stream in the Stream panel. */
  selectStream: (id: number | null) => void;
  /** Optimistically mark a stream closed after `stream_close`. */
  markStreamClosed: (id: number) => void;
  /** Drop every stream session (the panel's clear button). */
  clearStreams: () => void;
  /** Clear the Stream panel unread flag once it is on screen. */
  markStreamsRead: () => void;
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

export type MergeApplyResult = "applied" | "buffer-changed" | "disk-changed" | "failed" | "missing";
