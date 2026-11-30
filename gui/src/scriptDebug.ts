/**
 * Pure helpers for script-debug surfaces (notification text, script
 * console rendering). Kept out of the component/store modules so the
 * logic is testable without a DOM or the Monaco/Tauri import graph.
 */
import type { RunErrorDto, ScriptFrame, TraceSummary } from "./types";

/** Human text for a structured run error — mirrors the raw string
 *  `Display` used to produce (`interceptor <file> failed: …` plus
 *  stack lines) so banners and notifications stay familiar. */
export function describeRunError(error: RunErrorDto): string {
  const head =
    error.kind === "interceptor" && error.file
      ? `interceptor ${error.file} failed: ${error.message}`
      : error.message;
  const frames = error.stack.map(formatFrame);
  return frames.length > 0 ? `${head}\n${frames.join("\n")}` : head;
}

/** One stack line: `    at fn (file:line:col)` / file-only variant. */
export function formatFrame(frame: ScriptFrame): string {
  const location = `${frame.file}:${frame.line}:${frame.column}`;
  return frame.function
    ? `    at ${frame.function} (${location})`
    : `    at ${location}`;
}

/** Internal/remote frames have no editor to jump to. */
export function isLocalFrame(frame: ScriptFrame): boolean {
  const file = frame.file;
  return (
    file !== "eval_script" &&
    !file.includes("<") &&
    !file.includes(">") &&
    !/^https?:/i.test(file)
  );
}

/** `GET url (3 headers, 128 B)` / `200 url (…)` for a trace summary;
 *  `null` when the summary carries nothing to show. */
export function traceSummaryText(summary: TraceSummary): string | null {
  const head =
    summary.method ??
    (summary.status != null ? String(summary.status) : "");
  const url = summary.url ?? "";
  if (!head && !url) return null;
  const coords = `${head} ${url}`.trim();
  return `${coords} (${summary.headers} headers, ${summary.body_bytes} B)`;
}
