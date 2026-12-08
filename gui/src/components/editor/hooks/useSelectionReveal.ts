import { useEffect, type RefObject } from "react";

import type { monaco } from "../../../editor/setup";
import type { RequestSummary } from "../../../types";

/** Reveal the request selected in the request rail. */
export function useSelectionReveal(
  path: string,
  requests: RequestSummary[],
  selectedIndex: number | null,
  editorRef: RefObject<monaco.editor.IStandaloneCodeEditor | null>,
): void {
  useEffect(() => {
    const editor = editorRef.current;
    if (editor == null || selectedIndex == null) return;
    const request = requests.find((r) => r.index === selectedIndex) ?? requests[selectedIndex];
    if (!request) return;
    editor.revealLineInCenter(request.line);
    editor.setPosition({ lineNumber: request.line, column: 1 });
    editor.focus();
    // Only selection changes should move the cursor, not list refreshes.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [selectedIndex, path]);
}
