import { invoke } from "@tauri-apps/api/core";
import type {
  CompletionItem,
  Diagnostic,
  OpenedFile,
  RequestSummary,
  RunResult,
  WorkspaceNode,
} from "./types";

/** Typed wrappers around the Tauri commands. */
export const api = {
  openFile(path: string): Promise<OpenedFile> {
    return invoke<OpenedFile>("open_file", { path });
  },

  listRequests(path: string, content: string): Promise<RequestSummary[]> {
    return invoke<RequestSummary[]>("list_requests", { path, content });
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
  }): Promise<RunResult[]> {
    return invoke<RunResult[]>("run", {
      path: options.path,
      content: options.content,
      name: options.name ?? null,
      index: options.index ?? null,
      all: options.all,
      environment: options.environment,
      vars: options.vars ?? [],
    });
  },

  saveFile(path: string, content: string): Promise<void> {
    return invoke<void>("save_file", { path, content });
  },

  scanWorkspace(
    folders: string[],
    ignoredDirs: string[],
  ): Promise<WorkspaceNode[]> {
    return invoke<WorkspaceNode[]>("scan_workspace", { folders, ignoredDirs });
  },
};
