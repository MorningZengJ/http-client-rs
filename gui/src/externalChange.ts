/**
 * Pure decision logic for a disk snapshot observed for an open tab.
 * Kept free of store imports so the rules are unit-testable and the
 * store only performs the side effects.
 */

export type ExternalChangeAction =
  | "ignore" // same disk content we already handled (self-write echo)
  | "missing" // file disappeared
  | "adopt" // disk already equals the buffer: just clear dirty
  | "silent" // no unsaved edits: reload the buffer
  | "conflict"; // unsaved edits + a different disk version

export interface ExternalChangeTab {
  content: string;
  dirty: boolean;
  /** Last content common to the buffer and disk (3-way merge base). */
  mergeBase: string;
  /** Last content observed on disk; `null` = known missing. */
  lastDiskContent: string | null;
}

export function classifyExternalChange(
  tab: ExternalChangeTab,
  disk: string | null,
): ExternalChangeAction {
  if (disk === tab.lastDiskContent) return "ignore";
  if (disk === null) return "missing";
  if (disk === tab.content) return "adopt";
  // The user typed and undid back to the common base: no real local
  // change, so a reload cannot lose anything.
  if (tab.content === tab.mergeBase) return "silent";
  if (!tab.dirty) return "silent";
  return "conflict";
}
