/**
 * Pure planning for workspace deletions, undo/redo, and the autosave
 * rescheduling around them. Kept out of store.ts so the delete flow's
 * decisions are unit-testable; the store performs the IPC and side effects.
 */

import { samePath } from "./path";
import { pathsTouchedBy, topmostPaths } from "./workspaceSelection";

/** Tabs whose path is under one of the delete prefixes. */
export function affectedTabs(tabs: { path: string }[], paths: string[]): string[] {
  return tabs.filter((tab) => pathsTouchedBy([tab.path], paths).length > 0).map((tab) => tab.path);
}

/** Normalize a raw selection into the delete prefixes (nested entries are
 * collapsed into their ancestor). */
export function planDelete(rawPaths: string[]): string[] {
  return topmostPaths(rawPaths);
}

/** Selection paths the IPC did not actually delete (release their guard). */
export function mergeDeletedPaths(paths: string[], deletedPaths: string[]): string[] {
  const deleted = new Set(deletedPaths);
  return paths.filter((path) => !deleted.has(path));
}

/** Workspace roots remaining after a deletion removed some of them. */
export function nextRootsAfterRemoval(roots: string[], removedRoots: string[]): string[] {
  return roots.filter((root) => !removedRoots.some((removed) => samePath(root, removed)));
}

/** Workspace roots to add back after an undo (duplicates dropped). */
export function restoreRoots(roots: string[], restoredRoots: string[]): string[] {
  const next = [...roots];
  for (const root of restoredRoots) {
    if (!next.some((existing) => samePath(existing, root))) next.push(root);
  }
  return next;
}

/** Dirty tabs under a delete/undo prefix (redo's "would lose edits" check). */
export function dirtyTabsUnder(
  tabs: { path: string; dirty: boolean }[],
  paths: string[],
): string[] {
  return tabs
    .filter((tab) => tab.dirty && pathsTouchedBy([tab.path], paths).length > 0)
    .map((tab) => tab.path);
}

/** Dirty tabs whose autosave must be rescheduled after the operation. */
export function restoreSaveTargets(
  tabs: { path: string; dirty: boolean }[],
  paths: string[],
  isBlocked: (path: string) => boolean,
): string[] {
  return dirtyTabsUnder(tabs, paths).filter((path) => !isBlocked(path));
}
