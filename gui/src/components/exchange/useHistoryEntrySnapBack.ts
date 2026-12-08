import { useEffect, useRef } from "react";

interface HistoryEntryLike {
  id: string;
  ranAt: number;
}

/**
 * Snap a panel back to its default tab only when a re-run refreshed the
 * entry the user is already looking at (same id, newer ranAt). Switching
 * entries keeps the current tab so users can compare across entries.
 */
export function useHistoryEntrySnapBack(
  entry: HistoryEntryLike | undefined,
  reset: () => void,
): void {
  const entryId = entry?.id ?? null;
  const ranAt = entry?.ranAt ?? null;
  const prev = useRef({ id: entryId, ranAt });
  useEffect(() => {
    if (entryId && entryId === prev.current.id && ranAt !== prev.current.ranAt) {
      reset();
    }
    prev.current = { id: entryId, ranAt };
  }, [entryId, ranAt, reset]);
}
