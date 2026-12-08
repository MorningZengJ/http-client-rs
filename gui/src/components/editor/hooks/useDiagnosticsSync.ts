import { useEffect, type RefObject } from "react";

import { applyDiagnostics } from "../../../editor/markers";
import type { monaco } from "../../../editor/setup";
import type { Diagnostic } from "../../../types";

/** Push the store's diagnostics into Monaco markers. */
export function useDiagnosticsSync(
  diagnostics: Diagnostic[],
  editorRef: RefObject<monaco.editor.IStandaloneCodeEditor | null>,
): void {
  useEffect(() => {
    const editor = editorRef.current;
    if (editor) applyDiagnostics(editor, diagnostics);
  }, [diagnostics, editorRef]);
}
