import { api } from "../api";
import { activeTab, useStore } from "../store";
import type { CompletionKind, Diagnostic } from "../types";
import { LANGUAGE_ID } from "./httpLanguage";
import { monaco } from "./setup";

/** Convert analyze diagnostics (0-based) to Monaco markers (1-based). */
export function toMarkers(diagnostics: Diagnostic[]): monaco.editor.IMarkerData[] {
  return diagnostics.map((diagnostic) => ({
    severity:
      diagnostic.severity === "error" ? monaco.MarkerSeverity.Error : monaco.MarkerSeverity.Warning,
    message: diagnostic.message,
    startLineNumber: diagnostic.line + 1,
    startColumn: diagnostic.column + 1,
    endLineNumber: diagnostic.end_line + 1,
    endColumn: diagnostic.end_column + 1,
  }));
}

export function applyDiagnostics(
  editor: monaco.editor.IStandaloneCodeEditor,
  diagnostics: Diagnostic[],
): void {
  const model = editor.getModel();
  if (model) {
    monaco.editor.setModelMarkers(model, "httpc", toMarkers(diagnostics));
  }
}

function mapKind(kind: CompletionKind): monaco.languages.CompletionItemKind {
  switch (kind) {
    case "method":
      return monaco.languages.CompletionItemKind.Method;
    case "header":
      return monaco.languages.CompletionItemKind.Keyword;
    case "variable":
      return monaco.languages.CompletionItemKind.Variable;
    case "directive":
      return monaco.languages.CompletionItemKind.Keyword;
  }
}

let completionRegistered = false;
/** Monotonic request id: a response older than the latest request is
 *  dropped so fast typing cannot paint stale suggestions. */
let completionRequest = 0;

/**
 * Completion provider that delegates to the Rust `completions` command,
 * so suggestions share the exact same context rules as diagnostics.
 */
export function registerCompletionProvider(): void {
  if (completionRegistered) return;
  completionRegistered = true;

  monaco.languages.registerCompletionItemProvider(LANGUAGE_ID, {
    triggerCharacters: ["{", " ", ":", "=", "(", ".", "@"],
    async provideCompletionItems(model, position) {
      const request = ++completionRequest;
      const tab = activeTab(useStore.getState());
      // .http completions only apply to request buffers; JSON tabs use
      // Monaco's built-in JSON language service.
      if (!tab || tab.kind !== "http") return { suggestions: [] };

      let items;
      try {
        items = await api.completions(
          tab.path,
          model.getValue(),
          position.lineNumber - 1,
          position.column - 1,
          tab.activeEnv,
        );
      } catch {
        return { suggestions: [] };
      }
      // A newer keystroke already asked for completions; its result is
      // the one Monaco should show.
      if (request !== completionRequest) return { suggestions: [] };

      // Replace the partially typed token, but never the opening `{{`.
      const lineContent = model.getLineContent(position.lineNumber);
      let start = position.column - 1;
      while (start > 0 && !/[\s=:;,]/.test(lineContent[start - 1] ?? "")) {
        start -= 1;
      }
      if (lineContent.slice(start, start + 2) === "{{") start += 2;
      const range: monaco.IRange = {
        startLineNumber: position.lineNumber,
        endLineNumber: position.lineNumber,
        startColumn: start + 1,
        endColumn: position.column,
      };

      return {
        suggestions: items.map((item) => ({
          label: item.label,
          kind: mapKind(item.kind),
          insertText: item.insert_text,
          detail: item.detail ?? undefined,
          range,
        })),
      };
    },
  });
}
