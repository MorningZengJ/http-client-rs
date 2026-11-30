import type { HistoryEntry, RunResult } from "./types";

/**
 * Pure helpers for the request-history panel — no store imports so the
 * logic stays trivially testable and free of circular dependencies.
 *
 * An entry is unique per (source file, method, wire URL): `id` is built
 * from the request **as sent** (post-substitution, post-`onRequest`),
 * not `response.url`, which may be a redirect target.
 */

/** Maximum entries kept on disk and in the store. */
export const HISTORY_CAP = 200;

/** Uniqueness key for one executed endpoint of one file. */
export function makeHistoryId(
  path: string,
  method: string,
  url: string,
): string {
    // JSON-array key: unambiguous field boundaries without raw NULs
  // (paths and URLs may contain spaces or any delimiter).
  return JSON.stringify([path, method, url]);
}

/** Newest first. Stable, so same-ms batch entries keep file order. */
export function sortHistory(list: HistoryEntry[]): HistoryEntry[] {
  return [...list].sort((a, b) => b.ranAt - a.ranAt);
}

/**
 * Upsert every result of one run batch. One timestamp for the whole
 * batch; batch-internal duplicates collapse (last wins for content,
 * the first result's id becomes the selection — `run_all` file order).
 * Returns the capped next list plus the id the panels should follow.
 */
export function upsertHistory(
  list: HistoryEntry[],
  path: string,
  fileName: string,
  results: RunResult[],
  now: number = Date.now(),
): { next: HistoryEntry[]; selectedId: string } {
  const fresh = new Map<string, HistoryEntry>();
  let selectedId = "";
  for (const result of results) {
    const id = makeHistoryId(path, result.request.method, result.request.url);
    fresh.set(id, { id, path, fileName, ranAt: now, result });
    if (!selectedId) selectedId = id;
  }
  const rest = list.filter((entry) => !fresh.has(entry.id));
  const next = sortHistory([...fresh.values(), ...rest]).slice(0, HISTORY_CAP);
  return { next, selectedId };
}

/**
 * Parse + validate the on-disk JSON string. Never throws: bad JSON →
 * `[]`; bad entries are dropped individually; ids are recomputed from
 * the entry contents (self-heal); first occurrence of an id wins (the
 * file is stored newest-first); result is sorted and capped.
 */
export function sanitizeHistory(raw: string): HistoryEntry[] {
  let parsed: unknown;
  try {
    parsed = JSON.parse(raw);
  } catch {
    return [];
  }
  if (!Array.isArray(parsed)) return [];

  const seen = new Set<string>();
  const entries: HistoryEntry[] = [];
  for (const item of parsed) {
    const entry = coerceEntry(item);
    if (!entry || seen.has(entry.id)) continue;
    seen.add(entry.id);
    entries.push(entry);
  }
  return sortHistory(entries).slice(0, HISTORY_CAP);
}

/** Validate one raw JSON value into a HistoryEntry, or null. */
function coerceEntry(item: unknown): HistoryEntry | null {
  if (typeof item !== "object" || item === null) return null;
  const raw = item as Record<string, unknown>;
  const path = raw.path;
  const fileName = raw.fileName;
  const ranAt = raw.ranAt;
  const result = raw.result;
  if (typeof path !== "string" || path === "") return null;
  if (typeof fileName !== "string" || fileName === "") return null;
  if (typeof ranAt !== "number" || !Number.isFinite(ranAt)) return null;
  if (!isRunResult(result)) return null;
  return {
    // Recomputed rather than trusted: the id is derived data.
    id: makeHistoryId(path, result.request.method, result.request.url),
    path,
    fileName,
    ranAt,
    result,
  };
}

/** Structural check of the RunResult tree the two panels read. */
function isRunResult(value: unknown): value is RunResult {
  if (typeof value !== "object" || value === null) return false;
  const r = value as Record<string, unknown>;
  const request = r.request as Record<string, unknown> | undefined;
  const response = r.response as Record<string, unknown> | undefined;
  if (typeof request !== "object" || request === null) return false;
  if (typeof response !== "object" || response === null) return false;
  return (
    typeof request.method === "string" &&
    typeof request.url === "string" &&
    Array.isArray(request.headers) &&
    Array.isArray(response.headers) &&
    typeof response.status === "number" &&
    Array.isArray(response.body) &&
    typeof response.elapsed === "object" &&
    response.elapsed !== null &&
    Array.isArray(r.saved) &&
    Array.isArray(r.logs) &&
    // Tracing arrived later: entries written before it simply omit
    // the field; a present one must still be a list.
    (r.traces === undefined || Array.isArray(r.traces))
  );
}
