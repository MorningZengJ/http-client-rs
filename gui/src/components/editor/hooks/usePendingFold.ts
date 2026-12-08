import { useEffect, type RefObject } from "react";

import type { monaco } from "../../../editor/setup";
import { useStore } from "../../../store";

/** Fold the `<>` groups an auto-insert just created. */
export function usePendingFold(
  path: string,
  editorRef: RefObject<monaco.editor.IStandaloneCodeEditor | null>,
): void {
  const pendingFold = useStore((s) => s.pendingFold);
  useEffect(() => {
    if (!pendingFold) return;
    const store = useStore.getState();
    const contentOf = (target: string) => store.tabs.find((t) => t.path === target)?.content;
    const editor = editorRef.current;
    if (
      !editor ||
      pendingFold.path !== path ||
      contentOf(pendingFold.path) !== pendingFold.content
    ) {
      store.clearPendingFold(pendingFold.seq);
      return;
    }
    const { seq, lines } = pendingFold;
    let cancelled = false;
    const attempt = (tries: number) => {
      if (cancelled) return;
      const state = useStore.getState();
      if (state.tabs.find((t) => t.path === pendingFold.path)?.content !== pendingFold.content) {
        state.clearPendingFold(seq);
        return;
      }
      if (editor.getModel()?.getValue() === pendingFold.content) {
        editor.trigger("httpc", "editor.fold", {
          selectionLines: lines.map((line) => line - 1),
        });
        state.clearPendingFold(seq);
        return;
      }
      if (tries <= 0) {
        state.clearPendingFold(seq);
        return;
      }
      window.setTimeout(() => attempt(tries - 1), 50);
    };
    attempt(50);
    return () => {
      cancelled = true;
    };
  }, [pendingFold, path, editorRef]);
}
