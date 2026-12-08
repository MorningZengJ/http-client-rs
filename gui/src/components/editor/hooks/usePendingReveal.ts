import { useEffect, type RefObject } from "react";

import type { monaco } from "../../../editor/setup";
import { useStore } from "../../../store";

/** Apply a cross-file jump once this tab's editor is ready. */
export function usePendingReveal(
  path: string,
  editorRef: RefObject<monaco.editor.IStandaloneCodeEditor | null>,
  editorReady: boolean,
): void {
  const pendingReveal = useStore((s) => s.pendingReveal);
  useEffect(() => {
    const editor = editorRef.current;
    if (!editorReady || !editor || !pendingReveal || pendingReveal.path !== path) return;
    const { line, column } = pendingReveal;
    const model = editor.getModel();
    const lineNumber = model ? Math.min(line + 1, model.getLineCount()) : line + 1;
    const columnNumber = model
      ? Math.min(column + 1, model.getLineMaxColumn(lineNumber))
      : column + 1;
    editor.setPosition({ lineNumber, column: columnNumber });
    editor.revealLineInCenterIfOutsideViewport(lineNumber);
    editor.focus();
    useStore.getState().setPendingReveal(null);
  }, [pendingReveal, path, editorReady, editorRef]);
}
