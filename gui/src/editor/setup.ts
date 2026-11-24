import * as monaco from "monaco-editor";
import { loader } from "@monaco-editor/react";
// monaco-editor 0.57 exports map: `./*` → `./esm/vs/*.js`, so subpaths
// are relative to `vs/` (no `esm/vs` prefix).
import EditorWorker from "monaco-editor/editor/editor.worker?worker";
import JsonWorker from "monaco-editor/language/json/json.worker?worker";

/**
 * Bind monaco to the locally bundled copy — `@monaco-editor/react`
 * would otherwise pull the library from a CDN, which never loads in a
 * offline desktop app.
 */
loader.config({ monaco });

(self as unknown as { MonacoEnvironment: unknown }).MonacoEnvironment = {
  // Env/session JSON tabs rely on the official JSON language service
  // for syntax validation; everything else uses the generic editor worker.
  getWorker: (_moduleId: string, label: string) => {
    if (label === "json") return new JsonWorker();
    return new EditorWorker();
  },
};

export { monaco };
