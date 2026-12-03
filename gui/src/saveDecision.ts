/**
 * Pure decisions for the save pipeline. Kept out of store.ts so the gate
 * and post-write patch rules are unit-testable; the store owns the IPC,
 * tab patching and notifications.
 */

/** Result of a save attempt, mirroring the store's save contract. */
export type SaveResult = "saved" | "clean" | "conflict" | "failed" | "blocked" | "closed";

/** Minimal tab state the save gate and post-write patch need. */
export interface SaveTabView {
  dirty: boolean;
  content: string;
  mergeBase: string;
  lastDiskContent: string | null;
}

export type SaveGate = "closed" | "blocked" | "clean" | "ready";

/** Decide whether a save should proceed. */
export function gateSaveTab(tab: SaveTabView | null, blocked: boolean): SaveGate {
  if (!tab) return "closed";
  if (blocked) return "blocked";
  if (!tab.dirty) return "clean";
  return "ready";
}

/** Fields to patch after a successful write: edits typed while the write
 * was in flight stay dirty, and the written content becomes the new
 * merge base. */
export function savedTabPatch(
  current: SaveTabView,
  written: string,
): Pick<SaveTabView, "dirty" | "mergeBase" | "lastDiskContent"> {
  return {
    dirty: current.content !== written,
    mergeBase: written,
    lastDiskContent: written,
  };
}

/** Fields to patch after a 3-way merge write. The merge flow has always
 * marked the tab clean after the backend accepted the merged buffer, so
 * this stays distinct from `savedTabPatch`. */
export function mergedTabPatch(
  written: string,
): Pick<SaveTabView, "dirty" | "mergeBase" | "lastDiskContent"> {
  return { dirty: false, mergeBase: written, lastDiskContent: written };
}

/** True when a save outcome leaves the tab with no pending work. */
export function isSavedResult(result: SaveResult): boolean {
  return result === "saved" || result === "clean";
}
