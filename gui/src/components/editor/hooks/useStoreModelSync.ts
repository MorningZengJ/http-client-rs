import { useLayoutEffect, useRef, type RefObject } from "react";

import type { monaco } from "../../../editor/setup";

/**
 * Apply store→model content updates without the default full-range edit
 * cursor/scroll jump. Tab switches are left to Monaco's path effect.
 */
export function useStoreModelSync(
  path: string,
  content: string | null,
  editorRef: RefObject<monaco.editor.IStandaloneCodeEditor | null>,
): void {
  const syncedPathRef = useRef<string | null>(null);
  useLayoutEffect(() => {
    if (content === null) {
      syncedPathRef.current = null;
      return;
    }
    const pathChanged = syncedPathRef.current !== path;
    syncedPathRef.current = path;
    const editor = editorRef.current;
    if (pathChanged || !editor) return;
    const model = editor.getModel();
    if (!model || model.getValue() === content) return;
    const position = editor.getPosition();
    const scrollTop = editor.getScrollTop();
    editor.executeEdits("store-sync", [
      {
        range: model.getFullModelRange(),
        text: content,
        forceMoveMarkers: true,
      },
    ]);
    editor.pushUndoStop();
    if (position) editor.setPosition(position);
    editor.setScrollTop(scrollTop);
  }, [path, content, editorRef]);
}
