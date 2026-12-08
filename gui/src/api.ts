import { invoke } from "@tauri-apps/api/core";
import type {
  AnalyzeBuffer,
  AppSettings,
  CompletionItem,
  DeleteOutcome,
  Diagnostic,
  InheritedHeadersPreview,
  OpenedFile,
  ProbeResult,
  RedoOutcome,
  RequestSummary,
  ResolvedRequest,
  RunOutcome,
  SaveOutcome,
  ScriptPreviewReport,
  UndoOutcome,
  VariableDefinition,
  VariableEnvironment,
  WatchReport,
  WorkspaceNode,
  ScriptGlobalsSnapshot,
} from "./types";

/** Structured error from a Tauri command (mirrors Rust `IpcError`). */
export class ApiError extends Error {
  readonly code: string;
  readonly path?: string;

  constructor(code: string, message: string, path?: string) {
    super(message);
    this.name = "ApiError";
    this.code = code;
    this.path = path;
  }

  /** Keep `String(error)` identical to the old string errors (no
   *  "ApiError: " prefix in banners). */
  override toString(): string {
    return this.message;
  }
}

/** Invoke a command and normalize structured `IpcError` objects and
 *  legacy string errors into [`ApiError`]. */
async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (error) {
    if (error && typeof error === "object" && "message" in error) {
      const value = error as {
        code?: unknown;
        message?: unknown;
        path?: unknown;
      };
      if (typeof value.message === "string") {
        throw new ApiError(
          typeof value.code === "string" ? value.code : "unknown",
          value.message,
          typeof value.path === "string" ? value.path : undefined,
        );
      }
    }
    // Watcher/trash commands still reject with plain strings.
    if (typeof error === "string") {
      throw new ApiError("unknown", error);
    }
    throw error;
  }
}

/** Typed wrappers around the Tauri commands. */
export const api = {
  openFile(path: string): Promise<OpenedFile> {
    return call<OpenedFile>("open_file", { path });
  },

  /** Native open-file picker; the selected file is granted to the
   *  backend for this session (subsequent file commands accept it). */
  pickFile(
    filters: { name: string; extensions: string[] }[],
    title?: string | null,
  ): Promise<string | null> {
    return call<string | null>("pick_file", {
      filters,
      title: title ?? null,
    });
  },

  /** Native folder picker for writable settings (response output). */
  pickDirectory(title?: string | null): Promise<string | null> {
    return call<string | null>("pick_directory", { title: title ?? null });
  },

  /** Native folder picker that also persists a workspace root. Returns
   *  the full root list, or null when the dialog was cancelled. */
  pickWorkspaceRoot(title?: string | null): Promise<string[] | null> {
    return call<string[] | null>("pick_workspace_root", {
      title: title ?? null,
    });
  },

  removeWorkspaceRoot(path: string): Promise<string[]> {
    return call<string[]>("remove_workspace_root", { path });
  },

  /** One-time adoption of roots kept in localStorage by older builds. */
  migrateWorkspaceRoots(roots: string[]): Promise<string[]> {
    return call<string[]>("migrate_workspace_roots", { roots });
  },

  listRequests(path: string, content: string): Promise<RequestSummary[]> {
    return call<RequestSummary[]>("list_requests", { path, content });
  },

  /** Requests of a `.http` file read from disk (runRequest completions). */
  requestsInFile(path: string): Promise<RequestSummary[]> {
    return call<RequestSummary[]>("requests_in_file", { path });
  },

  diagnostics(path: string, content: string, environment: string | null): Promise<Diagnostic[]> {
    return call<Diagnostic[]>("diagnostics", { path, content, environment });
  },

  /** One refresh for the editor: requests + diagnostics + inherited headers. */
  analyzeBuffer(path: string, content: string, environment: string | null): Promise<AnalyzeBuffer> {
    return call<AnalyzeBuffer>("analyze_buffer", { path, content, environment });
  },

  completions(
    path: string,
    content: string,
    line: number,
    column: number,
    environment: string | null,
  ): Promise<CompletionItem[]> {
    return call<CompletionItem[]>("completions", {
      path,
      content,
      line,
      column,
      environment,
    });
  },

  run(options: {
    path: string;
    content: string;
    name?: string | null;
    index?: number | null;
    all: boolean;
    environment: string | null;
    vars?: string[];
    roots: string[];
    iterate?: string | null;
  }): Promise<RunOutcome> {
    return call<RunOutcome>("run", {
      request: {
        path: options.path,
        content: options.content,
        name: options.name ?? null,
        index: options.index ?? null,
        all: options.all,
        environment: options.environment,
        vars: options.vars ?? [],
        roots: options.roots,
        iterate: options.iterate ?? null,
      },
    });
  },

  /** Resolve the request whose request line is exactly `line` (1-based)
   *  the way a run would (env vars + session + directory header rules),
   *  for the Alt+Enter intention menu's cURL copy. */
  resolveRequest(
    path: string,
    content: string,
    line: number,
    environment: string | null,
    roots: string[],
  ): Promise<ResolvedRequest> {
    return call<ResolvedRequest>("resolve_request", {
      path,
      content,
      line,
      environment,
      roots,
    });
  },

  /** Preview the headers directory `.headers.*` rules contribute to every
   *  request block in the buffer. No network call; values keep their
   *  templates unless `environment` is selected. */
  previewInheritedHeaders(
    path: string,
    content: string,
    environment: string | null,
  ): Promise<InheritedHeadersPreview> {
    return call<InheritedHeadersPreview>("preview_inherited_headers", {
      path,
      content,
      environment,
    });
  },

  /** Run one interceptor script standalone — no request under test.
   *  Nested keys stay snake_case (serde field names), matching how
   *  `save_settings` passes `AppSettings`. */
  runScript(options: {
    scriptPath: string;
    httpPath?: string | null;
    requestName?: string | null;
    requestIndex?: number | null;
    environment?: string | null;
    syntheticResponse: boolean;
    /** Mounted workspace roots; `runRequest` in the preview stays
     *  inside them, same as a normal run. */
    roots: string[];
  }): Promise<ScriptPreviewReport> {
    return call<ScriptPreviewReport>("run_script", {
      request: {
        script_path: options.scriptPath,
        http_path: options.httpPath ?? null,
        request_name: options.requestName ?? null,
        request_index: options.requestIndex ?? null,
        environment: options.environment ?? null,
        synthetic_response: options.syntheticResponse,
        roots: options.roots,
      },
    });
  },

  /** `<>` filename → absolute path in the configured output dirs. */
  indexResponseRefs(
    path: string,
    content: string,
    roots: string[],
  ): Promise<Record<string, string>> {
    return call<Record<string, string>>("index_response_refs", {
      path,
      content,
      roots,
    });
  },

  saveFile(path: string, content: string, expectedContent: string | null): Promise<SaveOutcome> {
    return call<SaveOutcome>("save_file", {
      path,
      content,
      expectedContent,
    });
  },

  /** Read a text file for change detection; `null` = the file is gone. */
  readFile(path: string): Promise<string | null> {
    return call<string | null>("read_file", { path });
  },

  /** Create a new file; rejects when the path already exists. */
  createFile(path: string, content: string): Promise<void> {
    return call<void>("create_file", { path, content });
  },

  /** Skipped directory names come from the backend settings store. */
  scanWorkspace(folders: string[]): Promise<WorkspaceNode[]> {
    return call<WorkspaceNode[]>("scan_workspace", { folders });
  },

  /** Every directory under the mounted folders (empty folders included),
   *  for directory-scoped settings such as response output. */
  listWorkspaceDirs(folders: string[]): Promise<WorkspaceNode[]> {
    return call<WorkspaceNode[]>("list_workspace_dirs", { folders });
  },

  /** Rebuild the backend recursive watcher for these roots. */
  watchWorkspace(folders: string[]): Promise<WatchReport> {
    return call<WatchReport>("watch_workspace", { folders });
  },

  /** Move paths (files or whole folders) to the system Recycle Bin. */
  deletePaths(paths: string[], roots: string[]): Promise<DeleteOutcome> {
    return call<DeleteOutcome>("delete_paths", { paths, roots });
  },

  /** Restore the most recent workspace deletion (session stack). */
  undoDelete(): Promise<UndoOutcome | null> {
    return call<UndoOutcome | null>("undo_delete");
  },

  /** Re-delete the most recently undone workspace deletion. */
  redoDelete(roots: string[]): Promise<RedoOutcome | null> {
    return call<RedoOutcome | null>("redo_delete", { roots });
  },

  /** Current `settings.toml` snapshot. */
  getSettings(): Promise<AppSettings> {
    return call<AppSettings>("get_settings");
  },

  /** OS locale (BCP-47) for the `auto` UI language; null if unavailable. */
  systemLocale(): Promise<string | null> {
    return call<string | null>("system_locale");
  },

  /** Proxy URL the saved settings resolve to (status bar), if any. */
  effectiveProxy(): Promise<string | null> {
    return call<string | null>("effective_proxy");
  },

  /** Persist the whole settings tree. */
  saveSettings(settings: AppSettings): Promise<void> {
    return call<void>("save_settings", { settings });
  },

  /** Process-scoped `client.global` variables and headers. */
  scriptGlobals(): Promise<ScriptGlobalsSnapshot> {
    return call<ScriptGlobalsSnapshot>("script_globals");
  },

  /** Send one frame on a live WebSocket/GraphQL stream. */
  streamSend(id: number, text: string): Promise<void> {
    return call<void>("stream_send", { id, text });
  },

  /** Close a live stream; already-closed ids are a no-op. */
  streamClose(id: number): Promise<void> {
    return call<void>("stream_close", { id });
  },

  /** Close every backend stream (webview reload cleanup). */
  streamCloseAll(): Promise<void> {
    return call<void>("stream_close_all");
  },

  /** Wipe the interceptor script cache (online modules + stripped TS). */
  clearScriptCache(): Promise<void> {
    return call<void>("clear_script_cache");
  },

  /** Raw `<config>/history.json` contents, or `"[]"` when missing. */
  loadHistory(): Promise<string> {
    return call<string>("load_history");
  },

  /** Overwrite `<config>/history.json` (frontend owns the schema). */
  saveHistory(contents: string): Promise<void> {
    return call<void>("save_history", { contents });
  },

  /**
   * Probe `testUrl` through the DRAFT settings (tested before saving);
   * the backend also persists the URL for the next echo.
   */
  testConnection(testUrl: string, draft: AppSettings): Promise<ProbeResult> {
    return call<ProbeResult>("test_connection", { testUrl, draft });
  },

  /** Definition of `{{name}}` for the buffer at `path` (Ctrl+click jump). */
  jumpVariable(
    path: string,
    content: string,
    name: string,
    environment: string | null,
  ): Promise<VariableDefinition | null> {
    return call<VariableDefinition | null>("jump_variable", {
      path,
      content,
      name,
      environment,
    });
  },

  /** Every environment defining `{{name}}` (headers Ctrl+click menu). */
  variableEnvironments(path: string, name: string): Promise<VariableEnvironment[]> {
    return call<VariableEnvironment[]>("variable_environments", { path, name });
  },

  /** Resolve a file reference for Ctrl+Click. `<`/`>>` keep the
   *  `.http`-relative rule; `<>` response references also search the
   *  configured output directories. */
  jumpFileReference(
    path: string,
    reference: string,
    environment: string | null,
    roots: string[],
    responseRef = false,
  ): Promise<string | null> {
    return call<string | null>("jump_file_reference", {
      path,
      reference,
      environment,
      roots,
      responseRef,
    });
  },
};
