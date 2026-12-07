/**
 * Bridge from a `.http` run batch to the script console tool window.
 *
 * `RunResult` already carries each request's `console.*` logs (and,
 * with script-debug tracing on, its hook timeline); the console shows
 * them grouped per request instead of the old Response-panel Logs tab.
 * Pure data — no React or store imports — so the store builds payloads
 * and the tests validate the shape in isolation.
 */
import type { RunErrorDto, RunResult, ScriptLog, ScriptTest, ScriptTrace } from "./types";

/** One request's console output within a run batch. */
export interface ConsoleRun {
  /** Request name, falling back to `METHOD url` for unnamed requests. */
  label: string;
  /** Response status of the request (colors the section header chip). */
  status: number;
  logs: ScriptLog[];
  /** Hook timeline rows; empty unless script-debug tracing was on. */
  traces: ScriptTrace[];
  /** `client.test()` results from this request's response handler. */
  tests: ScriptTest[];
}

/** One run's payload in the script console tool window: a standalone
 *  preview run, the buffered output of a failed `.http` run, or the
 *  per-request output of a successful one. Entries accumulate for the
 *  app's lifetime (append-only; cleared only by the user). */
export interface ScriptConsoleEntry {
  /** Source label — the interceptor file name (preview), the
   *  `.http` file (failed or successful run). */
  title: string;
  /** Epoch ms of the run that produced this entry. */
  ranAt: number;
  logs: ScriptLog[];
  traces: ScriptTrace[];
  error: RunErrorDto | null;
  /** Preview wall-clock duration; null for a failed `.http` run. */
  durationMs: number | null;
  /** Successful run batches only: one entry per request, in run
   *  order. Absent for preview/failed payloads (which carry the flat
   *  `logs`/`traces`/`error` fields instead). */
  runs?: ConsoleRun[];
}

/** Console entries kept for the app's lifetime; once the list grows
 *  past this cap the oldest entries are dropped (guards long sessions
 *  from unbounded growth). */
export const MAX_CONSOLE_ENTRIES = 500;

/** Append one run's payload (newest last), trimming past the cap.
 *  Pure: returns a fresh array, never mutates the input. */
export function appendConsoleEntry(
  entries: ScriptConsoleEntry[],
  entry: ScriptConsoleEntry,
): ScriptConsoleEntry[] {
  const next = [...entries, entry];
  return next.length > MAX_CONSOLE_ENTRIES ? next.slice(next.length - MAX_CONSOLE_ENTRIES) : next;
}

/** Build one `ConsoleRun` per result, in run order. */
export function consoleRunsFromResults(results: RunResult[]): ConsoleRun[] {
  return results.map((result) => ({
    label: result.request.name ?? `${result.request.method} ${result.request.url}`,
    status: result.response.status,
    logs: result.logs,
    traces: result.traces ?? [],
    tests: result.tests ?? [],
  }));
}

/** True when any run produced console output worth surfacing. */
export function hasConsoleOutput(runs: ConsoleRun[]): boolean {
  return runs.some((run) => run.logs.length > 0 || run.traces.length > 0 || run.tests.length > 0);
}
