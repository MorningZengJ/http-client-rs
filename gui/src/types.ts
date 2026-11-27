/** Mirrors of the Rust DTOs returned by Tauri commands (snake_case). */

import type { UiLanguage } from "./i18n/languages";

export interface RequestSummary {
  index: number;
  name: string | null;
  method: string;
  url: string;
  /** 1-based line of the request line. */
  line: number;
}

export interface OpenedFile {
  path: string;
  content: string;
  requests: RequestSummary[];
  environments: string[];
  active_environment: string | null;
}

/** Result of a version-checked `save_file` (serde tag = `status`). */
export type SaveOutcome =
  | { status: "saved" }
  | { status: "conflict"; disk_content: string | null };

export type Severity = "error" | "warning";

export interface Diagnostic {
  line: number;
  column: number;
  end_line: number;
  end_column: number;
  severity: Severity;
  message: string;
}

export type CompletionKind = "method" | "header" | "variable";

export interface CompletionItem {
  label: string;
  kind: CompletionKind;
  detail: string | null;
  insert_text: string;
}

/** Where Ctrl+click on a `{{variable}}` should navigate. */
export interface VariableDefinition {
  file: string;
  /** 0-based line. */
  line: number;
  /** 0-based column (UTF-16 units, Monaco-style). */
  column: number;
}

/** serde serializes std::time::Duration as { secs, nanos }. */
export interface Duration {
  secs: number;
  nanos: number;
}

export interface ExecResponse {
  status: number;
  reason: string;
  url: string;
  headers: [string, string][];
  body: number[];
  elapsed: Duration;
}

export interface SavedFile {
  path: string;
  written: boolean;
}

export interface RequestFlags {
  no_redirect: boolean;
  no_cookie_jar: boolean;
  no_auto_encoding: boolean;
}

export interface SaveTarget {
  path: string;
  force: boolean;
}

export interface ExtractRule {
  name: string;
  source: string;
}

export interface HttpRequest {
  name: string | null;
  method: string;
  url: string;
  headers: [string, string][];
  body: string | null;
  line: number;
  flags: RequestFlags;
  save_targets: SaveTarget[];
  extract: ExtractRule[];
}

/** One `console.*` line emitted by an interceptor script. */
export interface ScriptLog {
  level: string;
  message: string;
  file: string | null;
  phase: string | null;
}

export interface RunResult {
  selected_environment: string | null;
  request: HttpRequest;
  response: ExecResponse;
  saved: SavedFile[];
  /** Body auto-saved next to the .http file this run (GUI auto-save);
   *  absent on history entries written before the feature. */
  auto_saved?: SavedFile | null;
  logs: ScriptLog[];
}

/** One recorded execution in the request-history panel. */
export interface HistoryEntry {
  /** Uniqueness key: source path + method + wire URL (see history.ts). */
  id: string;
  /** Absolute path of the `.http` file the run started from (group key). */
  path: string;
  /** Basename of `path`, shown as the group header. */
  fileName: string;
  /** Epoch ms of the run that last upserted this entry. */
  ranAt: number;
  /** The full result as it went out / came back at `ranAt`. */
  result: RunResult;
}

/** Node of the workspace tree returned by the `scan_workspace` command. */
export interface WorkspaceNode {
  /** Absolute path (files and directories alike). */
  path: string;
  name: string;
  is_dir: boolean;
  /** Present on directories only. */
  children?: WorkspaceNode[];
}

/* ---- workspace watcher / recycle-bin deletion (mirrors trash_ops.rs) ---- */

export interface WatchFailure {
  path: string;
  error: string;
}

export interface WatchReport {
  watched: string[];
  failed: WatchFailure[];
}

export interface DeletedEntry {
  path: string;
  is_dir: boolean;
  undo_available: boolean;
}

export interface DeleteFailure {
  path: string;
  error: string;
}

export interface DeleteOutcome {
  deleted: DeletedEntry[];
  failed: DeleteFailure[];
  removed_roots: string[];
  can_undo: boolean;
  can_redo: boolean;
}

export interface UndoOutcome {
  restored: string[];
  failed: DeleteFailure[];
  restored_roots: string[];
  can_undo: boolean;
  can_redo: boolean;
}

export interface RedoOutcome {
  deleted: DeletedEntry[];
  failed: DeleteFailure[];
  removed_roots: string[];
  can_undo: boolean;
  can_redo: boolean;
}

/* ---- settings (mirrors of gui/src-tauri/src/settings.rs) ---- */

/** Visual skin — see `src/skins/` (one file per skin). */
export type SkinKind = "console" | "rack" | "ide";

export type ProxyMode = "system" | "direct" | "manual";
export type ProxyProtocol = "http" | "socks5";

/** Where imported requests are inserted when appending to a `.http` file. */
export type ImportAppendPosition = "head" | "tail";

export interface ManualProxy {
  protocol: ProxyProtocol;
  host: string;
  port: number;
  username: string | null;
  password: string | null;
}

export interface ProxySettings {
  mode: ProxyMode;
  manual: ManualProxy;
  /** Last connection-test URL, echoed back on the next open. */
  last_test_url: string | null;
}

/** The whole `settings.toml` tree (field names are serde snake_case). */
export interface AppSettings {
  request_timeout_secs: number;
  /** Idle seconds before dirty buffers are saved; `0` disables it. */
  auto_save_idle_secs: number;
  font_family: string;
  font_size: number;
  completion_ignore_case: boolean;
  word_wrap: boolean;
  trust_all_certs: boolean;
  interceptors_enabled: boolean;
  ignored_dirs: string[];
  import_append_position: ImportAppendPosition;
  run_request_key: string;
  run_all_key: string;
  trigger_suggest_key: string;
  format_key: string;
  skin: SkinKind;
  /** `auto` follows the OS locale; other values are registered codes. */
  language: UiLanguage;
  proxy: ProxySettings;
}

/** Result of `test_connection` (serde camelCase on the Rust side). */
export interface ProbeResult {
  success: boolean;
  status_code?: number | null;
  latency_ms: number;
  error?: string | null;
  error_kind?: string | null;
}
