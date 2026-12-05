import { isPathWithin, normalizePath } from "../path";
import type { SaveResult } from "../saveDecision";

/** How long a deleted path stays off-limits to in-flight `openPath` calls. */
export const RECENTLY_DELETED_MS = 10_000;

/**
 * Module-level mutable state shared by the store actions and slices:
 * debounce handles, in-flight guards, and short-lived path sets.
 */
export const runtime = {
  refreshTimer: null as ReturnType<typeof setTimeout> | null,
  pendingRefresh: new Set<string>(),
  openingPaths: new Set<string>(),
  pendingIdleSave: new Set<string>(),
  idleSaveTimer: null as ReturnType<typeof setTimeout> | null,

  scanSeq: 0,
  scanBusy: false,
  scanQueued: null as { silent: boolean } | null,
  workspaceRefreshTimer: null as ReturnType<typeof setTimeout> | null,
  watchChain: Promise.resolve() as Promise<void>,
  watchWarned: false,

  inFlightSaves: new Map<string, Promise<SaveResult>>(),
  autoSaveBlocked: [] as string[],
  suspendedSavePaths: new Set<string>(),
  diskBusyPaths: new Set<string>(),
  externalChecksBusy: new Set<string>(),
  externalRecheck: new Set<string>(),
  missingNotified: new Set<string>(),
  envRefreshTimer: null as ReturnType<typeof setTimeout> | null,
  headersRefreshTimer: null as ReturnType<typeof setTimeout> | null,
  closingFlush: null as Promise<boolean> | null,

  recentlyDeleted: new Map<string, number>(),
  lastUndoRestored: [] as string[],

  /** Monotonic id for `pendingFold` requests (see AppState). */
  foldSeq: 0,
};

export function isAutoSaveBlocked(path: string): boolean {
  return runtime.autoSaveBlocked.some((blocked) => isPathWithin(path, blocked));
}

export function markRecentlyDeleted(paths: string[]): void {
  const until = Date.now() + RECENTLY_DELETED_MS;
  for (const path of paths) runtime.recentlyDeleted.set(normalizePath(path), until);
}

export function clearRecentlyDeleted(paths: string[]): void {
  for (const path of paths) runtime.recentlyDeleted.delete(normalizePath(path));
}

export function isRecentlyDeleted(path: string): boolean {
  const key = normalizePath(path);
  const until = runtime.recentlyDeleted.get(key);
  if (until === undefined) return false;
  if (Date.now() <= until) return true;
  runtime.recentlyDeleted.delete(key);
  return false;
}
