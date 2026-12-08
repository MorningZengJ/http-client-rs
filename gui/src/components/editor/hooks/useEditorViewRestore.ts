import { useEffect, useRef, type RefObject } from "react";

import type { monaco } from "../../../editor/setup";
import { readEditorView } from "../../../editorViews";
import { useStore } from "../../../store";

/** Restore a file's last cursor/scroll the first time its model mounts. */
export function useEditorViewRestore(
  path: string,
  editorRef: RefObject<monaco.editor.IStandaloneCodeEditor | null>,
  editorReady: boolean,
  setCursor: (line: number, column: number) => void,
): void {
  const restoredPathRef = useRef<string | null>(null);
  useEffect(() => {
    if (restoredPathRef.current === path) return;
    const editor = editorRef.current;
    if (!editor) return;
    if (useStore.getState().pendingReveal?.path === path) return;
    const saved = readEditorView(path);
    if (!saved) {
      restoredPathRef.current = path;
      return;
    }
    const raf = requestAnimationFrame(() => {
      const ed = editorRef.current;
      const model = ed?.getModel();
      if (!ed || !model || restoredPathRef.current === path) return;
      restoredPathRef.current = path;
      const pos = model.validatePosition({
        lineNumber: saved.line,
        column: saved.column,
      });
      ed.setPosition(pos);
      ed.setScrollTop(saved.scrollTop);
      setCursor(pos.lineNumber, pos.column);
    });
    return () => cancelAnimationFrame(raf);
  }, [path, editorReady, editorRef, setCursor]);
}
