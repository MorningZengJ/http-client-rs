import * as monaco from "monaco-editor";
import { loader } from "@monaco-editor/react";
// monaco-editor 0.57 exports map: `./*` → `./esm/vs/*.js`, so subpaths
// are relative to `vs/` (no `esm/vs` prefix).
import EditorWorker from "monaco-editor/editor/editor.worker?worker";
import JsonWorker from "monaco-editor/language/json/json.worker?worker";
import TsWorker from "monaco-editor/language/typescript/ts.worker?worker";
import HtmlWorker from "monaco-editor/language/html/html.worker?worker";
import CssWorker from "monaco-editor/language/css/css.worker?worker";
import YamlWorker from "./yaml.worker?worker";
import { registerInterceptorScriptTypes } from "./interceptorTypes";
import { registerModelBridge } from "./modelBridge";
import { modelUriForPath } from "./modelUri";

/**
 * Bind monaco to the locally bundled copy — `@monaco-editor/react`
 * would otherwise pull the library from a CDN, which never loads in a
 * offline desktop app.
 */
loader.config({ monaco });

(self as unknown as { MonacoEnvironment: unknown }).MonacoEnvironment = {
  // JSON tabs rely on the official JSON language service; interceptor
  // tabs (javascript/typescript) need the TypeScript worker — without
  // it Monaco's JS/TS IntelliSense (completions, hover, diagnostics)
  // never starts. HTML/CSS use their own language services (also for
  // the Format action); everything else uses the generic editor worker.
  getWorker: (_moduleId: string, label: string) => {
    if (label === "json") return new JsonWorker();
    if (label === "typescript" || label === "javascript") return new TsWorker();
    if (label === "html") return new HtmlWorker();
    if (label === "css" || label === "scss" || label === "less") {
      return new CssWorker();
    }
    // monaco-yaml's language server runs in its own worker (see
    // headersLanguages.ts); the shim keeps it bundled by Vite.
    if (label === "yaml") return new YamlWorker();
    return new EditorWorker();
  },
};

// Global API declarations for interceptor scripts (runRequest, fetch,
// HttpRequest/HttpResponse) — registered before the first interceptor
// tab opens.
registerInterceptorScriptTypes();

// Dev-only escape hatch: UI probe scripts (CDP) read editor markers
// and models through `window.__monaco`. Never present in production
// builds (`import.meta.env.DEV` is false there).
if (import.meta.env.DEV) {
  (window as unknown as { __monaco?: typeof monaco }).__monaco = monaco;
}

// The store (re)opens files without importing Monaco; let it drop a
// stale model through this bridge now that the runtime is loaded.
registerModelBridge({
  disposeModel: (path) => {
    monaco.editor.getModel(monaco.Uri.parse(modelUriForPath(path)))?.dispose();
  },
});

export { monaco };
