import * as monaco from "monaco-editor";
import { loader } from "@monaco-editor/react";
// monaco-editor 0.57 exports map: `./*` → `./esm/vs/*.js`, so subpaths
// are relative to `vs/` (no `esm/vs` prefix).
import EditorWorker from "monaco-editor/editor/editor.worker?worker";

/**
 * Bind monaco to the locally bundled copy — `@monaco-editor/react`
 * would otherwise pull the library from a CDN, which never loads in a
 * offline desktop app.
 */
loader.config({ monaco });

(self as unknown as { MonacoEnvironment: unknown }).MonacoEnvironment = {
  getWorker: () => new EditorWorker(),
};

export { monaco };
