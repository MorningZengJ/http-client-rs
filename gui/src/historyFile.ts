import { sanitizeHistoryEntries } from "./history";
import type { HistoryEntry } from "./types";

/**
 * On-disk history format.
 *
 * v1 stored `ExecResponse.body` as a plain `number[]`, so every byte
 * became ~3.5 characters of decimal JSON (and files hit the backend's
 * 64 MiB cap silently). v2 stores the body as base64 (`body_b64`), keeps
 * the original byte count (`body_bytes`), and truncates individual
 * bodies at [`HISTORY_BODY_LIMIT`] with an explicit `body_truncated`
 * flag. Reading v1 files stays supported.
 */
export const HISTORY_BODY_LIMIT = 8 * 1024 * 1024;

interface HistoryFileV2 {
  version: 2;
  entries: unknown[];
}

function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null;
}

function isV2(value: unknown): value is HistoryFileV2 {
  return isObject(value) && value.version === 2 && Array.isArray(value.entries);
}

/** Encode the current in-memory entries for `save_history`. */
export function encodeHistoryFile(
  entries: HistoryEntry[],
  bodyLimit: number = HISTORY_BODY_LIMIT,
): string {
  const encoded = entries.map((entry) => {
    const response = entry.result.response;
    const body = response.body;
    const originalBytes =
      typeof response.body_bytes === "number" && response.body_bytes >= body.length
        ? response.body_bytes
        : body.length;
    const truncated = response.body_truncated === true || body.length > bodyLimit;
    const kept = truncated ? body.slice(0, bodyLimit) : body;
    // Drop the decimal-array form; `body_b64` replaces it on disk.
    const { body: _body, ...rest } = response;
    return {
      ...entry,
      result: {
        ...entry.result,
        response: {
          ...rest,
          body_b64: bytesToBase64(kept),
          body_bytes: originalBytes,
          body_truncated: truncated,
        },
      },
    };
  });
  return JSON.stringify({ version: 2, entries: encoded });
}

/** Parse either the v2 object form or the legacy v1 array form. */
export function decodeHistoryFile(raw: string): HistoryEntry[] {
  let parsed: unknown;
  try {
    parsed = JSON.parse(raw);
  } catch {
    return [];
  }
  if (Array.isArray(parsed)) {
    return sanitizeHistoryEntries(parsed);
  }
  if (!isV2(parsed)) return [];
  return sanitizeHistoryEntries(parsed.entries.map(hydrateBody));
}

/** Turn one v2 entry into the in-memory shape (`body: number[]`). */
function hydrateBody(item: unknown): unknown {
  if (!isObject(item) || !isObject(item.result) || !isObject(item.result.response)) {
    return item;
  }
  const response = item.result.response;
  if (typeof response.body_b64 !== "string") return item;
  try {
    const body = base64ToBytes(response.body_b64);
    return {
      ...item,
      result: {
        ...item.result,
        response: {
          ...response,
          body,
          body_bytes: typeof response.body_bytes === "number" ? response.body_bytes : body.length,
          body_truncated: response.body_truncated === true,
        },
      },
    };
  } catch {
    // A corrupt body makes the whole entry unusable; `sanitizeHistoryEntries`
    // drops it because `response.body` is missing.
    return item;
  }
}

function bytesToBase64(bytes: number[]): string {
  let out = "";
  // `String.fromCharCode(...chunk)` overflows the argument limit for
  // large bodies; 32k arguments stay well below it.
  const chunk = 0x8000;
  for (let index = 0; index < bytes.length; index += chunk) {
    out += btoa(String.fromCharCode(...bytes.slice(index, index + chunk)));
  }
  return out;
}

function base64ToBytes(text: string): number[] {
  const binary = atob(text);
  const bytes = new Array<number>(binary.length);
  for (let index = 0; index < binary.length; index += 1) {
    bytes[index] = binary.charCodeAt(index);
  }
  return bytes;
}
