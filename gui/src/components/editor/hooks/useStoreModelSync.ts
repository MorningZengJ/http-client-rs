import { useEffect, useLayoutEffect, useRef, type RefObject } from "react";

import { modelUriForPath } from "../../../editor/modelUri";
import type { monaco } from "../../../editor/setup";

type Editor = monaco.editor.IStandaloneCodeEditor;

/**
 * Push `content` into the editor's model when the model belongs to `path`
 * and differs from the store. The URI check keeps a path switch from
 * writing the new tab's content into the model Monaco is about to swap
 * out (`<Editor path>` updates the model in a passive effect, after this
 * component's layout effect). Returns whether an edit was applied.
 */
export function syncModelContent(editor: Editor, path: string, content: string): boolean {
  const model = editor.getModel();
  if (!model || model.uri.toString() !== modelUriForPath(path)) return false;
  if (model.getValue() === content) return false;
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
  return true;
}

/**
 * Apply store→model content updates without the default full-range edit
 * cursor/scroll jump. Runs when the editor is ready and the store content
 * changes, and after Monaco swaps models: a remounted tab reuses its
 * existing model by URI, which `@monaco-editor/react` does not overwrite
 * with `value`, so the store is the only source of truth here.
 */
export function useStoreModelSync(
  path: string,
  content: string | null,
  editorRef: RefObject<Editor | null>,
  editorReady: boolean,
): void {
  const latestRef = useRef({ path, content });
  latestRef.current = { path, content };

  useLayoutEffect(() => {
    if (!editorReady || content === null) return;
    const editor = editorRef.current;
    if (!editor) return;
    syncModelContent(editor, path, content);
  }, [editorReady, path, content, editorRef]);

  useEffect(() => {
    if (!editorReady) return;
    const editor = editorRef.current;
    if (!editor) return;
    const disposable = editor.onDidChangeModel(() => {
      const latest = latestRef.current;
      if (latest.content === null) return;
      syncModelContent(editor, latest.path, latest.content);
    });
    return () => disposable.dispose();
  }, [editorReady, editorRef]);
}
