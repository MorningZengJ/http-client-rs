/** Mirrors of the Rust DTOs returned by Tauri commands (snake_case). */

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

export interface RunResult {
  selected_environment: string | null;
  request: HttpRequest;
  response: ExecResponse;
  saved: SavedFile[];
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
