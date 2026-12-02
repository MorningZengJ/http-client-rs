import type { RequestSummary } from "../types";

/**
 * Strict cursor-line match for the Alt+Enter intention menu: the line
 * must be exactly a request's line (the method+URL row), with no
 * walk-back — unlike run_request and the gutter ▶, which accept any
 * line of a block. Editing a header or body line must not pop a menu
 * that offers to run or convert the request.
 */
export function requestAtLine(
  requests: RequestSummary[],
  line: number,
): RequestSummary | null {
  return requests.find((request) => request.line === line) ?? null;
}
