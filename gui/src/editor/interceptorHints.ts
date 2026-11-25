import { api } from "../api";
import { activeTab, useStore } from "../store";
import type { WorkspaceNode } from "../types";
import { monaco } from "./setup";

/**
 * Completions inside `runRequest(...)` string arguments of
 * interceptor scripts:
 *
 * - 1st argument → `.http` file paths relative to the interceptor's
 *   directory (the resolution base `runRequest` uses),
 * - 2nd argument → `### names` of the target file, read from disk via
 *   the `requests_in_file` command.
 *
 * Registered once from EditorPane's onMount alongside the `.http`
 * language provider; no-ops for every other buffer/context.
 */
let registered = false;

function normalize(path: string): string {
  return path.replace(/\\/g, "/");
}

function dirname(path: string): string {
  const index = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  return index > 0 ? path.slice(0, index) : "";
}

/** Absolute-or-relative check for a runRequest file argument. */
function isAbsolutePath(path: string): boolean {
  return /^(?:[a-zA-Z]:[\\/]|[\\/]{2}|\/)/.test(path);
}

function resolveTarget(baseDir: string, fileArg: string): string {
  if (isAbsolutePath(fileArg)) return fileArg;
  const base = normalize(baseDir).replace(/\/+$/, "");
  return `${base}/${fileArg}`;
}

/** `target` relative to directory `base`, or null when outside it. */
function relativeTo(base: string, target: string): string | null {
  const b = normalize(base).replace(/\/+$/, "");
  const t = normalize(target);
  if (!t.startsWith(`${b}/`)) return null;
  return t.slice(b.length + 1);
}

function collectHttpFiles(nodes: WorkspaceNode[], out: string[] = []): string[] {
  for (const node of nodes) {
    if (node.is_dir && node.children) {
      collectHttpFiles(node.children, out);
    } else if (!node.is_dir && /\.(http|rest)$/i.test(node.name)) {
      out.push(node.path);
    }
  }
  return out;
}

export function registerRunRequestCompletions(): void {
  if (registered) return;
  registered = true;

  const provider: monaco.languages.CompletionItemProvider = {
    triggerCharacters: ['"', "'", ",", "/", "\\"],
    async provideCompletionItems(model, position) {
      const tab = activeTab(useStore.getState());
      if (!tab || tab.kind !== "interceptor") return { suggestions: [] };

      const linePrefix = model.getValueInRange({
        startLineNumber: position.lineNumber,
        startColumn: 1,
        endLineNumber: position.lineNumber,
        endColumn: position.column,
      });
      const replaceRange = (typed: string): monaco.IRange => ({
        startLineNumber: position.lineNumber,
        startColumn: position.column - typed.length,
        endLineNumber: position.lineNumber,
        endColumn: position.column,
      });

      // Second argument: cursor inside the second string literal —
      // suggest `### names` of the file named in the first argument.
      const byName =
        /runRequest\(\s*["']([^"']*)["']\s*,\s*["']([^"']*)$/.exec(linePrefix);
      if (byName) {
        const target = resolveTarget(dirname(tab.path), byName[1]);
        let summaries;
        try {
          summaries = await api.requestsInFile(target);
        } catch {
          // Missing/unparsable target: silent, like every other hint.
          return { suggestions: [] };
        }
        const range = replaceRange(byName[2]);
        return {
          suggestions: summaries
            .filter((summary) => summary.name !== null)
            .map((summary) => ({
              label: summary.name as string,
              kind: monaco.languages.CompletionItemKind.Function,
              detail: `${summary.method} ${summary.url}`,
              insertText: summary.name as string,
              range,
            })),
        };
      }

      // First argument: cursor inside the first string literal —
      // suggest workspace `.http` paths relative to this interceptor
      // (exactly how runRequest resolves them at runtime).
      const byFile = /runRequest\(\s*["']([^"']*)$/.exec(linePrefix);
      if (byFile) {
        const baseDir = dirname(tab.path);
        const files = collectHttpFiles(useStore.getState().workspace)
          .map((path) => relativeTo(baseDir, path))
          .filter((path): path is string => path !== null);
        const range = replaceRange(byFile[1]);
        return {
          suggestions: files.map((path) => ({
            label: path,
            kind: monaco.languages.CompletionItemKind.File,
            insertText: path,
            range,
          })),
        };
      }

      return { suggestions: [] };
    },
  };

  monaco.languages.registerCompletionItemProvider("javascript", provider);
  monaco.languages.registerCompletionItemProvider("typescript", provider);
}
