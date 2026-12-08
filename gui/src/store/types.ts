import type { ConflictsSlice } from "./slices/conflicts";
import type { ConsoleSlice } from "./slices/console";
import type { HistorySlice } from "./slices/history";
import type { RunSlice } from "./slices/run";
import type { SettingsSlice } from "./slices/settings";
import type { StreamSlice } from "./slices/streams";
import type { TabsSlice } from "./slices/tabs";
import type { WorkspaceSlice } from "./slices/workspace";
import type { ScriptConsoleEntry } from "../consolePayload";
import type { FileKind } from "../editor/fileLanguage";
import type { Diagnostic, InheritedHeadersBlock, RequestSummary, RunResult } from "../types";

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

/** Fields owned by the composition root rather than a slice. */
export interface BaseState {
  /** Cursor target to apply once the tab becomes active. */
  pendingReveal: { path: string; line: number; column: number } | null;
  /** `<>` groups to fold once the editor has applied `content`. */
  pendingFold: {
    path: string;
    lines: number[];
    seq: number;
    content: string;
  } | null;
  /** Editor cursor (Ln/Col) for the status bar. */
  cursor: { line: number; column: number };
  /** Formats the active buffer, registered by the active editor tab. */
  formatter: (() => void) | null;
  setCursor: (line: number, column: number) => void;
  registerFormatter: (formatter: (() => void) | null) => void;
  /** Simulated offline mode (session-only). */
  offline: boolean;
  toggleOffline: () => void;
  syncFromModel: (next: {
    activePath: string | null;
    settingsOpen: boolean;
    settingsActive: boolean;
  }) => void;
  restoreSession: () => Promise<void>;
  createNewFile: (kind: NewFileKind, dir: string, fileName: string) => Promise<string | null>;
  createHttpFileWithContent: (
    dir: string,
    fileName: string,
    content: string,
  ) => Promise<string | null>;
  writeImportEnvironment: (
    dir: string,
    envName: string,
    variables: Record<string, string>,
  ) => Promise<string | null>;
  newEnvironmentFile: (dir: string) => Promise<void>;
  openFilePicker: () => Promise<void>;
  setContent: (content: string) => void;
  setContentAt: (path: string, content: string) => void;
  selectRequest: (index: number) => void;
  setActiveEnv: (env: string | null, path?: string) => void;
  save: () => Promise<void>;
  setPendingReveal: (target: { path: string; line: number; column: number } | null) => void;
  clearPendingFold: (seq: number) => void;
  requestFold: (path: string, lines: number[], content: string) => void;
}

/** Full store state: composition-root fields intersected with each slice. */
export type AppState = BaseState &
  ConflictsSlice &
  ConsoleSlice &
  HistorySlice &
  RunSlice &
  SettingsSlice &
  StreamSlice &
  TabsSlice &
  WorkspaceSlice;

export type MergeApplyResult = "applied" | "buffer-changed" | "disk-changed" | "failed" | "missing";
