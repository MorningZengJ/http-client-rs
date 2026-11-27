import i18n from "./i18n";

/** Human byte size for the editor status row and response meta (`2.1 KB`). */
export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  return `${(bytes / 1024).toFixed(1)} KB`;
}

/** serde `Duration` ({ secs, nanos }) → `87 ms` / `1.24 s`. */
export function formatElapsed(elapsed: {
  secs: number;
  nanos: number;
}): string {
  const ms = elapsed.secs * 1000 + elapsed.nanos / 1_000_000;
  return ms < 1000 ? `${Math.round(ms)} ms` : `${(ms / 1000).toFixed(2)} s`;
}

/** HTTP status → the status-* class shared with the settings probe. */
export function statusClass(status: number): string {
  if (status >= 200 && status < 300) return "status-2xx";
  if (status >= 300 && status < 400) return "status-3xx";
  if (status >= 400 && status < 500) return "status-4xx";
  if (status >= 500) return "status-5xx";
  return "status-net";
}

/** Epoch ms → `14:32:05` for the execution-summary clock. */
export function formatClock(ms: number): string {
  return new Date(ms).toLocaleTimeString(i18n.language);
}

/**
 * Pretty-print when `text` parses as JSON; otherwise return it
 * unchanged. Backs the 格式化/原文 toggle on both body viewers.
 */
export function tryPrettyJson(text: string): {
  pretty: string;
  ok: boolean;
} {
  try {
    return { pretty: JSON.stringify(JSON.parse(text), null, 2), ok: true };
  } catch {
    return { pretty: text, ok: false };
  }
}
