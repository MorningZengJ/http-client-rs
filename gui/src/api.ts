import { invoke } from "@tauri-apps/api/core";
import type {
  AppSettings,
  CompletionItem,
  DeleteOutcome,
  Diagnostic,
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
  WatchReport,
  WorkspaceNode,
} from "./types";

/** Typed wrappers around the Tauri commands. */
export const api = {
  openFile(path: string): Promise<OpenedFile> {
    return invoke<OpenedFile>("open_file", { path });
  },

  /** Native open-file picker; the selected file is granted to the
   *  backend for this session (subsequent file commands accept it). */
  pickFile(
    filters: { name: string; extensions: string[] }[],
    title?: string | null,
  ): Promise<string | null> {
    return invoke<string | null>("pick_file", {
      filters,
      title: title ?? null,
    });
  },

  /** Native folder picker for writable settings (response output). */
  pickDirectory(title?: string | null): Promise<string | null> {
    return invoke<string | null>("pick_directory", { title: title ?? null });
  },

  /** Native folder picker that also persists a workspace root. Returns
   *  the full root list, or null when the dialog was cancelled. */
  pickWorkspaceRoot(title?: string | null): Promise<string[] | null> {
    return invoke<string[] | null>("pick_workspace_root", {
      title: title ?? null,
    });
  },

  removeWorkspaceRoot(path: string): Promise<string[]> {
    return invoke<string[]>("remove_workspace_root", { path });
  },

  /** One-time adoption of roots kept in localStorage by older builds. */
  migrateWorkspaceRoots(roots: string[]): Promise<string[]> {
    return invoke<string[]>("migrate_workspace_roots", { roots });
  },

  listRequests(path: string, content: string): Promise<RequestSummary[]> {
    return invoke<RequestSummary[]>("list_requests", { path, content });
  },

  /** Requests of a `.http` file read from disk (runRequest completions). */
  requestsInFile(path: string): Promise<RequestSummary[]> {
    return invoke<RequestSummary[]>("requests_in_file", { path });
  },

  diagnostics(
    path: string,
    content: string,
    environment: string | null,
  ): Promise<Diagnostic[]> {
    return invoke<Diagnostic[]>("diagnostics", { path, content, environment });
  },

  completions(
    path: string,
    content: string,
    line: number,
    column: number,
    environment: string | null,
  ): Promise<CompletionItem[]> {
    return invoke<CompletionItem[]>("completions", {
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
  }): Promise<RunOutcome> {
    return invoke<RunOutcome>("run", {
      request: {
        path: options.path,
        content: options.content,
        name: options.name ?? null,
        index: options.index ?? null,
        all: options.all,
        environment: options.environment,
        vars: options.vars ?? [],
        roots: options.roots,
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
    return invoke<ResolvedRequest>("resolve_request", {
      path,
      content,
      line,
      environment,
      roots,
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
    return invoke<ScriptPreviewReport>("run_script", {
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
    return invoke<Record<string, string>>("index_response_refs", {
      path,
      content,
      roots,
    });
  },

  saveFile(
    path: string,
    content: string,
    expectedContent: string | null,
  ): Promise<SaveOutcome> {
    return invoke<SaveOutcome>("save_file", {
      path,
      content,
      expectedContent,
    });
  },

  /** Read a text file for change detection; `null` = the file is gone. */
  readFile(path: string): Promise<string | null> {
    return invoke<string | null>("read_file", { path });
  },

  /** Create a new file; rejects when the path already exists. */
  createFile(path: string, content: string): Promise<void> {
    return invoke<void>("create_file", { path, content });
  },

  /** Skipped directory names come from the backend settings store. */
  scanWorkspace(folders: string[]): Promise<WorkspaceNode[]> {
    return invoke<WorkspaceNode[]>("scan_workspace", { folders });
  },

  /** Every directory under the mounted folders (empty folders included),
   *  for directory-scoped settings such as response output. */
  listWorkspaceDirs(folders: string[]): Promise<WorkspaceNode[]> {
    return invoke<WorkspaceNode[]>("list_workspace_dirs", { folders });
  },

  /** Rebuild the backend recursive watcher for these roots. */
  watchWorkspace(folders: string[]): Promise<WatchReport> {
    return invoke<WatchReport>("watch_workspace", { folders });
  },

  /** Move paths (files or whole folders) to the system Recycle Bin. */
  deletePaths(paths: string[], roots: string[]): Promise<DeleteOutcome> {
    return invoke<DeleteOutcome>("delete_paths", { paths, roots });
  },

  /** Restore the most recent workspace deletion (session stack). */
  undoDelete(): Promise<UndoOutcome | null> {
    return invoke<UndoOutcome | null>("undo_delete");
  },

  /** Re-delete the most recently undone workspace deletion. */
  redoDelete(roots: string[]): Promise<RedoOutcome | null> {
    return invoke<RedoOutcome | null>("redo_delete", { roots });
  },

  /** Current `settings.toml` snapshot. */
  getSettings(): Promise<AppSettings> {
    return invoke<AppSettings>("get_settings");
  },

  /** OS locale (BCP-47) for the `auto` UI language; null if unavailable. */
  systemLocale(): Promise<string | null> {
    return invoke<string | null>("system_locale");
  },

  /** Proxy URL the saved settings resolve to (status bar), if any. */
  effectiveProxy(): Promise<string | null> {
    return invoke<string | null>("effective_proxy");
  },

  /** Persist the whole settings tree. */
  saveSettings(settings: AppSettings): Promise<void> {
    return invoke<void>("save_settings", { settings });
  },

  /** Wipe the interceptor script cache (online modules + stripped TS). */
  clearScriptCache(): Promise<void> {
    return invoke<void>("clear_script_cache");
  },

  /** Raw `<config>/history.json` contents, or `"[]"` when missing. */
  loadHistory(): Promise<string> {
    return invoke<string>("load_history");
  },

  /** Overwrite `<config>/history.json` (frontend owns the schema). */
  saveHistory(contents: string): Promise<void> {
    return invoke<void>("save_history", { contents });
  },

  /**
   * Probe `testUrl` through the DRAFT settings (tested before saving);
   * the backend also persists the URL for the next echo.
   */
  testConnection(testUrl: string, draft: AppSettings): Promise<ProbeResult> {
    return invoke<ProbeResult>("test_connection", { testUrl, draft });
  },

  /** Definition of `{{name}}` for the buffer at `path` (Ctrl+click jump). */
  jumpVariable(
    path: string,
    content: string,
    name: string,
    environment: string | null,
  ): Promise<VariableDefinition | null> {
    return invoke<VariableDefinition | null>("jump_variable", {
      path,
      content,
      name,
      environment,
    });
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
    return invoke<string | null>("jump_file_reference", {
      path,
      reference,
      environment,
      roots,
      responseRef,
    });
  },
};
