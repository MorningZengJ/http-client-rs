/**
 * Bridge from a `.http` run batch to the script console tool window.
 *
 * `RunResult` already carries each request's `console.*` logs (and,
 * with script-debug tracing on, its hook timeline); the console shows
 * them grouped per request instead of the old Response-panel Logs tab.
 * Pure data — no React or store imports — so the store builds payloads
 * and the tests validate the shape in isolation.
 */
import type { RunResult, ScriptLog, ScriptTrace } from "./types";

/** One request's console output within a run batch. */
export interface ConsoleRun {
  /** Request name, falling back to `METHOD url` for unnamed requests. */
  label: string;
  /** Response status of the request (colors the section header chip). */
  status: number;
  logs: ScriptLog[];
  /** Hook timeline rows; empty unless script-debug tracing was on. */
  traces: ScriptTrace[];
}

/** Build one `ConsoleRun` per result, in run order. */
export function consoleRunsFromResults(results: RunResult[]): ConsoleRun[] {
  return results.map((result) => ({
    label: result.request.name ?? `${result.request.method} ${result.request.url}`,
    status: result.response.status,
    logs: result.logs,
    traces: result.traces ?? [],
  }));
}

/** True when any run produced console output worth surfacing. */
export function hasConsoleOutput(runs: ConsoleRun[]): boolean {
  return runs.some((run) => run.logs.length > 0 || run.traces.length > 0);
}
