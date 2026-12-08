import type { HistoryEntry, HttpRequest, RequestSummary, RunResult } from "./types";

/**
 * Pure helpers for the request-history panel — no store imports so the
 * logic stays trivially testable and free of circular dependencies.
 *
 * An entry is unique per (source file, request block): a `###`-named
 * block keys on its name alone — editing the method or URL and
 * re-running refreshes the row. An unnamed block has no identity but
 * what it sends, so it keys on the request **as sent**
 * (post-substitution, post-`onRequest`), not `response.url`, which may
 * be a redirect target.
 */

/** Maximum entries kept on disk and in the store. */
export const HISTORY_CAP = 200;

/** The `###` name identifying a request block, or null for unnamed.
 *  Hooks may legally clear `name` or set `""` (the parser drops empty
 *  names); those blocks have no name to key on. */
function historyName(name: unknown): string | null {
  return typeof name === "string" && name !== "" ? name : null;
}

/** Uniqueness key for one request block of one file: its `###` name
 *  when it has one, else method + URL as sent. The named form is a
 *  2-item JSON array, the unnamed one 3 — the two never collide. */
export function makeHistoryId(
  path: string,
  request: Pick<HttpRequest, "name" | "method" | "url">,
): string {
  // JSON-array key: unambiguous field boundaries without raw NULs
  // (paths, names and URLs may contain spaces or any delimiter).
  const name = historyName(request.name);
  return name === null
    ? JSON.stringify([path, request.method, request.url])
    : JSON.stringify([path, name]);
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
    // `# @no-log` keeps sensitive exchanges out of the on-disk history.
    if (result.request.flags.no_log) continue;
    const id = makeHistoryId(path, result.request);
    fresh.set(id, { id, path, fileName, ranAt: now, result });
    if (!selectedId) selectedId = id;
  }
  const rest = list.filter((entry) => !fresh.has(entry.id));
  const next = sortHistory([...fresh.values(), ...rest]).slice(0, HISTORY_CAP);
  return { next, selectedId };
}

/**
 * Locate the request block a history entry came from, in the summaries
 * of the content about to run — the same rule as the id. Named blocks
 * match by name (first match, like the backend's `HttpFile::select`).
 * Unnamed ones try method + URL, but a summary URL is the raw
 * `{{template}}` while the recorded one is the wire URL after
 * substitution and `onRequest`, so templated URLs fall back to the
 * (method-checked) recorded line.
 */
export function locateHistoryRequest(
  summaries: RequestSummary[],
  request: Pick<HttpRequest, "name" | "method" | "url" | "line">,
): RequestSummary | undefined {
  const name = historyName(request.name);
  if (name !== null) {
    return summaries.find((summary) => summary.name === name);
  }
  return (
    summaries.find((summary) => summary.method === request.method && summary.url === request.url) ??
    summaries.find((summary) => summary.method === request.method && summary.line === request.line)
  );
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
  return sanitizeHistoryEntries(parsed);
}

/**
 * Validate an already-parsed JSON value (v1 array or a normalized v2
 * entry list). Exposed so `historyFile.ts` can hydrate base64 bodies
 * before validation without re-serializing the whole history.
 */
export function sanitizeHistoryEntries(parsed: unknown): HistoryEntry[] {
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
    id: makeHistoryId(path, result.request),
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
