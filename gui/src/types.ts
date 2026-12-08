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
export type SaveOutcome = { status: "saved" } | { status: "conflict"; disk_content: string | null };

export type Severity = "error" | "warning";

export interface Diagnostic {
  line: number;
  column: number;
  end_line: number;
  end_column: number;
  severity: Severity;
  message: string;
}

export type CompletionKind = "method" | "header" | "variable" | "directive";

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

/** One environment that defines a `{{variable}}` (headers Ctrl+click). */
export interface VariableEnvironment extends VariableDefinition {
  environment: string;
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
  /** Original body size when restored from a truncated history entry. */
  body_bytes?: number;
  /** True when the stored history entry kept only the first bytes. */
  body_truncated?: boolean;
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
  /** `# @no-log` — do not record this request in history. */
  no_log?: boolean;
}

/** Protocol version token on the request line. */
export type HttpVersion =
  "HTTP/1.0" | "HTTP/1.1" | "HTTP/2" | "HTTP/2 (Prior Knowledge)" | "HTTP/3";

export interface SaveTarget {
  path: string;
  force: boolean;
}

export interface ExtractRule {
  name: string;
  source: string;
}

/** One inline `< {% ... %}` / `> {% ... %}` handler script. */
export interface InlineScript {
  source: string;
  /** 1-based line of the opening `<` / `>` line. */
  line: number;
}

/** Mirrors Rust `ScriptSource`. */
export type ScriptSource = { Inline: InlineScript } | { File: { path: string; line: number } };

/** One `client.test()` result from a response handler. */
export interface ScriptTest {
  name: string;
  passed: boolean;
  message?: string | null;
  line?: number | null;
}

/** Process-scoped `client.global` values, for the console's Globals view. */
export interface ScriptGlobalsSnapshot {
  variables: Record<string, string>;
  headers: [string, string][];
}

/** Wire kind of a live stream (mirrors Rust `StreamKind`). */
export type StreamKind = "sse" | "ndjson" | "websocket" | "graphql";
export type StreamDirection = "incoming" | "outgoing";

/** Payloads of the `stream-event` Tauri event (serde tag = `type`). */
export type StreamEventDto =
  | {
      type: "opened";
      id: number;
      kind: StreamKind;
      name: string | null;
      method: string;
      url: string;
      /** Epoch milliseconds. */
      at: number;
    }
  | { type: "message"; id: number; direction: StreamDirection; text: string; at: number }
  | { type: "error"; id: number; message: string; at: number }
  | { type: "closed"; id: number; at: number };

/** `# @proxy` / `# @no-proxy` override; manual URLs are redacted in DTOs. */
export type RequestProxy = { kind: "direct" } | { kind: "manual"; url: string };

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
  /** Requested protocol version; absent for reqwest's default negotiation. */
  version?: HttpVersion | null;
  /** `@timeout` (read timeout for new packets). */
  timeout?: Duration | null;
  /** `@connection-timeout`. */
  connection_timeout?: Duration | null;
  /** Per-request proxy override; absent inherits the run-wide setting. */
  proxy?: RequestProxy | null;
  /** `< {% ... %}` scripts, run before variable substitution. */
  pre_scripts?: ScriptSource[];
  /** `> {% ... %}` scripts, run after the response. */
  response_scripts?: ScriptSource[];
}

/** Payload of `resolve_request` (mirrors Rust `ResolvedRequest`). */
export interface ResolvedRequest {
  request: HttpRequest | null;
  /** false = substitution failed; `request` keeps `{{placeholders}}`. */
  resolved: boolean;
  /** Env file / header-rules load failure — the copy proceeded anyway. */
  warning: string | null;
}

/** One header directory rules contribute to a request block. */
export interface InheritedHeader {
  name: string;
  /** Raw template, with known environment variables substituted for display. */
  value: string;
  /** `override: true` replaces the request's own same-named headers. */
  force_override: boolean;
  /** Absolute path of the `.headers.*` file that supplied the header. */
  file: string;
  /** 0-based line of the raw value token; null when unlocatable. */
  line: number | null;
  /** 0-based UTF-16 column of the raw value token; null when unlocatable. */
  column: number | null;
}

/** Inherited headers for one request block, with their editor anchor. */
export interface InheritedHeadersBlock {
  /** 1-based request line. */
  line: number;
  /** 1-based last header line; the request line when the block has none. */
  header_end_line: number;
  headers: InheritedHeader[];
}

/** Payload of `preview_inherited_headers` (mirrors the Rust DTO). */
export interface InheritedHeadersPreview {
  blocks: InheritedHeadersBlock[];
  /** Broken `.headers.*` file; `blocks` is empty then. */
  warning: string | null;
}

/** Payload of `analyze_buffer`: one editor refresh in one IPC call. */
export interface AnalyzeBuffer {
  /** `null` when the buffer does not parse. */
  requests: RequestSummary[] | null;
  diagnostics: Diagnostic[];
  inherited_headers: InheritedHeadersPreview;
}

/** One `console.*` line emitted by an interceptor script. */
export interface ScriptLog {
  level: string;
  message: string;
  file: string | null;
  phase: string | null;
  /** 1-based call site of the `console.*` call — absent when the
   *  engine could not attribute a frame to it. */
  line?: number;
  /** 1-based column accompanying `line`. */
  column?: number;
}

/** 1-based line/column position inside a script file. */
export interface ScriptPosition {
  line: number;
  column: number;
}

/** One parsed frame of a JS call stack. */
export interface ScriptFrame {
  file: string;
  line: number;
  column: number;
  function?: string;
}

/** Structured view of a fatal run error (mirrors Rust `ErrorInfo`). */
export interface RunErrorDto {
  /** `interceptor` / `script` when a handler failed, else `other`. */
  kind: "interceptor" | "script" | "other";
  /** `{phase}: {detail}` for script errors; the cause chain otherwise. */
  message: string;
  file?: string;
  phase?: string;
  /** Topmost interceptor-frame position of a JS throw. */
  position?: ScriptPosition;
  /** Full parsed call stack (empty for Rust-side failures). */
  stack: ScriptFrame[];
}

/** Outcome of one traced script phase. */
export type TraceStatus = "ok" | "error" | "timeout";

/** Lightweight request/response snapshot at a hook boundary — counts
 *  and coordinates only, never body contents. */
export interface TraceSummary {
  method: string | null;
  url: string | null;
  status: number | null;
  headers: number;
  body_bytes: number;
}

/** One traced script phase — a row of the execution timeline. */
export interface ScriptTrace {
  phase: string;
  file: string | null;
  status: TraceStatus;
  /** Hook wall-clock duration; null for load frames. */
  elapsed_ms: number | null;
  summary: TraceSummary | null;
}

export interface RunResult {
  selected_environment: string | null;
  request: HttpRequest;
  response: ExecResponse;
  saved: SavedFile[];
  /** Body auto-saved this run (GUI response output); absent when the
   *  output toggle is off and on history entries written before the
   *  feature. */
  auto_saved?: SavedFile | null;
  /** Why the automatic body save failed; the run itself still
   *  succeeded. The frontend surfaces this as a warning. */
  auto_save_error?: string | null;
  logs: ScriptLog[];
  /** Traced hook lifecycle records when the script-debug toggle was
   *  on; absent on history entries written before tracing existed. */
  traces?: ScriptTrace[];
  /** `client.test()` results from response handler scripts. */
  tests?: ScriptTest[];
}

/** Payload of the `run` command (mirrors Rust `RunOutcome`). */
export interface RunOutcome {
  results: RunResult[];
  /** `null` on success; structured so failures render a clickable
   *  stack instead of parsing free text. */
  error: RunErrorDto | null;
  /** Buffered console lines of a failed run, not attached to any result. */
  pending_logs: ScriptLog[];
  /** Buffered trace records of a failed run. */
  pending_traces: ScriptTrace[];
}

/** Payload of the `run_script` command (mirrors ScriptPreviewReport). */
export interface ScriptPreviewReport {
  logs: ScriptLog[];
  traces: ScriptTrace[];
  error: RunErrorDto | null;
  /** Request after `onRequest`; null when that phase failed. */
  request_after: HttpRequest | null;
  /** Response after the synthetic `onResponse`, when requested. */
  response_after: ExecResponse | null;
  duration_ms: number;
}

/** One recorded execution in the request-history panel. */
export interface HistoryEntry {
  /** Uniqueness key: source path + `###` name, or source path + method
   *  + wire URL for unnamed requests (see history.ts). */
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
export type ProxyProtocol = "http" | "https" | "socks5";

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

/** One directory-scoped response-output override. */
export interface OutputRule {
  /** Directory the rule applies to, recursively. Absolute, or relative
   *  to a mounted workspace root (e.g. `A/AA`). */
  dir: string;
  /** Output directory. Absolute, or relative to the workspace root that
   *  matched the rule. Empty = no override (inherit the nearest ancestor
   *  or the default); the tree UI never stores empty paths. */
  path: string;
}

/** Response-body output (the files referenced by `<>`). */
export interface ResponseOutputSettings {
  /** Write response bodies and insert `<>` references at all
   *  (off by default). */
  enabled: boolean;
  /** Default output directory; empty = beside the `.http` file. */
  dir: string;
  /** Per-folder overrides. The closest matching folder wins; a folder
   *  without its own rule inherits the nearest parent or the default. */
  rules: OutputRule[];
}

/**
 * Configurable `.http` editor colors (serde snake_case, hex strings
 * `#RRGGBB` or `#RRGGBBAA`). Defaults mirror the built-in `httpc-dark`
 * theme; the Settings page edits a draft copy of this tree.
 */
export interface EditorColorScheme {
  // Syntax tokens
  separator: string;
  comment: string;
  keyword: string;
  variable: string;
  annotation: string;
  attribute_name: string;
  attribute_value: string;
  string: string;
  number: string;
  keyword_constant: string;
  /** Custom header names in `.headers.*` rule files. */
  header_custom: string;
  // Editor chrome
  editor_background: string;
  editor_foreground: string;
  editor_line_highlight_background: string;
  editor_line_number_foreground: string;
  editor_line_number_active_foreground: string;
  editor_cursor_foreground: string;
  editor_selection_background: string;
  editor_inactive_selection_background: string;
  editor_indent_guide_background: string;
  editor_indent_guide_active_background: string;
  editor_widget_background: string;
  editor_widget_border: string;
  editor_suggest_widget_background: string;
  editor_suggest_widget_border: string;
  editor_suggest_widget_selected_background: string;
  input_background: string;
  input_border: string;
  focus_border: string;
  scrollbar_slider_background: string;
  scrollbar_slider_hover_background: string;
  scrollbar_slider_active_background: string;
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
  /** Trace interceptor hook lifecycle into each run's results (the
   *  execution timeline); off by default. */
  script_debug: boolean;
  /** Wall-clock budget per inline handler script, in seconds. */
  script_timeout_secs: number;
  /** Allow handler scripts to run shell commands. Separate high-risk
   *  opt-in, off by default; the interceptor switch does not enable it. */
  script_exec_enabled: boolean;
  /** Check GitHub Releases at startup and when Settings opens. */
  auto_check_updates: boolean;
  /** Download an available update in the background; install still asks. */
  auto_download_updates: boolean;
  ignored_dirs: string[];
  /** Backend-owned workspace roots; `save_settings` ignores this field. */
  workspace_roots: string[];
  import_append_position: ImportAppendPosition;
  /** Command id → binding list overrides (see `src/keymap/commands.ts`).
   *  Absent command = factory default; `[]` = explicitly unbound. */
  keybindings: Record<string, string[]>;
  /** @deprecated Pre-keymap single-string fields; read as a fallback for
   *  settings files written by older builds. The keymap wins when both
   *  are present. */
  run_request_key: string;
  /** @deprecated See `run_request_key`. */
  run_all_key: string;
  /** @deprecated See `run_request_key`. */
  trigger_suggest_key: string;
  /** @deprecated See `run_request_key`. */
  format_key: string;
  skin: SkinKind;
  /** `auto` follows the OS locale; other values are registered codes. */
  language: UiLanguage;
  proxy: ProxySettings;
  response_output: ResponseOutputSettings;
  /** User-editable `.http` editor color scheme. */
  editor_colors: EditorColorScheme;
}

/** Result of `test_connection` (serde snake_case on the Rust side). */
export interface ProbeResult {
  success: boolean;
  status_code?: number | null;
  latency_ms: number;
  error?: string | null;
  error_kind?: string | null;
}
