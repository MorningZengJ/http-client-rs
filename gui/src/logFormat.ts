import { tryPrettyJson } from "./format";

/**
 * Content sniffing for interceptor `console.*` messages.
 *
 * The backend joins arguments with spaces and JSON-stringifies objects
 * (`crates/httpc-core/src/intercept/engine.rs`), so a message may be a
 * plain string, a whole JSON document, or text followed by one. There
 * is no content-type on `ScriptLog`, so the Logs tab classifies the
 * text here and renders each kind appropriately.
 */

export type LogKind =
  | "json"
  | "ndjson"
  | "xml"
  | "html"
  | "form"
  | "image"
  | "text";

/** Monaco language ids used for the highlighted log block. */
export type LogLanguage = "json" | "xml" | "html";

export interface LogAnalysis {
  kind: LogKind;
  /** Text before a trailing JSON/XML payload; "" when the whole message is the payload. */
  prefix: string;
  /** Text passed to the highlighted viewer; "" for form/image/text. */
  formatted: string;
  language: LogLanguage | null;
  /** Decoded form fields, present for `form` only. */
  pairs: [string, string][] | null;
  /** `data:image/…;base64,…` URI, present for `image` only. */
  imageSrc: string | null;
  /** Whether the 格式化/原文 control is meaningful (false for text/tooLarge). */
  canToggle: boolean;
  /** Message exceeded MAX_FORMAT_CHARS and is shown raw with a notice. */
  tooLarge: boolean;
}

/** Single-message formatting ceiling (characters, not bytes). */
export const MAX_FORMAT_CHARS = 256 * 1024;

const LINE_RE = /\r\n|\r|\n/;
const IMAGE_DATA_URI_RE =
  /^data:(image\/[a-z0-9.+-]+)((?:;[a-z0-9=._-]+)*);base64,([a-z0-9+/=\s]+)$/i;
const MARKUP_START_RE =
  /^<(?:[!?]|\/?[A-Za-z][A-Za-z0-9._:-]*(?=\s|\/?>))/;
const HTML_DOC_RE = /^(?:<!doctype\s+html\b|<html(?=\s|\/?>))/i;
const FORM_KEY_RE = /^[A-Za-z0-9_.~%\[\]]+$/;

/** How many whitespace-preceded payload candidates to try (bounds worst case). */
const MAX_TRAILING_CANDIDATES = 64;

function textResult(): LogAnalysis {
  return {
    kind: "text",
    prefix: "",
    formatted: "",
    language: null,
    pairs: null,
    imageSrc: null,
    canToggle: false,
    tooLarge: false,
  };
}

function payloadResult(
  kind: Exclude<LogKind, "text" | "form" | "image">,
  formatted: string,
  prefix = "",
): LogAnalysis {
  const language: LogLanguage =
    kind === "ndjson" ? "json" : kind;
  return {
    kind,
    prefix,
    formatted,
    language,
    pairs: null,
    imageSrc: null,
    canToggle: true,
    tooLarge: false,
  };
}

/**
 * Classify one log message: image → NDJSON → whole JSON → XML/HTML →
 * form-encoded → trailing JSON/XML (mixed `console.log("label", obj)`).
 */
export function analyzeLogMessage(message: string): LogAnalysis {
  const trimmed = message.trim();
  if (trimmed === "") return textResult();
  if (message.length > MAX_FORMAT_CHARS) {
    return { ...textResult(), tooLarge: true };
  }

  return (
    analyzeImage(trimmed) ??
    analyzeNdjson(trimmed) ??
    analyzeWholeJson(trimmed) ??
    analyzeWholeMarkup(trimmed) ??
    analyzeForm(trimmed) ??
    analyzeTrailing(trimmed) ??
    textResult()
  );
}

function analyzeImage(text: string): LogAnalysis | null {
  const match = IMAGE_DATA_URI_RE.exec(text);
  if (!match) return null;
  const payload = match[3].replace(/\s+/g, "");
  if (payload === "") return null;
  return {
    kind: "image",
    prefix: "",
    formatted: "",
    language: null,
    pairs: null,
    imageSrc: `data:${match[1]}${match[2]};base64,${payload}`,
    canToggle: true,
    tooLarge: false,
  };
}

function analyzeNdjson(text: string): LogAnalysis | null {
  const lines = text.split(LINE_RE).filter((line) => line.trim() !== "");
  if (lines.length < 2) return null;

  const pretty: string[] = [];
  for (const line of lines) {
    const body = line.trim();
    if (!body.startsWith("{") && !body.startsWith("[")) return null;
    const parsed = tryPrettyJson(body);
    if (!parsed.ok) return null;
    pretty.push(parsed.pretty);
  }
  return payloadResult("ndjson", pretty.join("\n\n"));
}

function analyzeWholeJson(text: string): LogAnalysis | null {
  if (!text.startsWith("{") && !text.startsWith("[")) return null;
  const parsed = tryPrettyJson(text);
  if (!parsed.ok) return null;
  return payloadResult("json", parsed.pretty);
}

function analyzeWholeMarkup(text: string): LogAnalysis | null {
  const body = text.trimEnd();
  if (!MARKUP_START_RE.test(body) || !body.endsWith(">")) return null;
  return markupResult(body);
}

function markupResult(body: string): LogAnalysis {
  const html = HTML_DOC_RE.test(body);
  return payloadResult(html ? "html" : "xml", body);
}

function looksLikeMarkup(text: string): boolean {
  // Requires a closing tag (or self-closing root) so prose such as
  // `a < b` / `prefix <tag>` does not get highlighted as markup.
  return (
    MARKUP_START_RE.test(text) &&
    text.endsWith(">") &&
    (/<\/[A-Za-z][^>]*>/.test(text) || /\/>$/.test(text))
  );
}

function analyzeForm(text: string): LogAnalysis | null {
  if (/\s/.test(text) || !text.includes("&")) return null;
  const segments = text.split("&");
  if (segments.length < 2) return null;

  const pairs: [string, string][] = [];
  for (const segment of segments) {
    const eq = segment.indexOf("=");
    if (eq <= 0) return null;
    const key = segment.slice(0, eq);
    if (!FORM_KEY_RE.test(key)) return null;
    pairs.push([decodeFormPart(key), decodeFormPart(segment.slice(eq + 1))]);
  }
  return {
    kind: "form",
    prefix: "",
    formatted: "",
    language: null,
    pairs,
    imageSrc: null,
    canToggle: true,
    tooLarge: false,
  };
}

function decodeFormPart(value: string): string {
  try {
    return decodeURIComponent(value.replace(/\+/g, " "));
  } catch {
    return value;
  }
}

function analyzeTrailing(text: string): LogAnalysis | null {
  let candidates = 0;
  for (let i = 1; i < text.length; i++) {
    const char = text[i];
    if (char !== "{" && char !== "[" && char !== "<") continue;
    // console.log joins arguments with spaces; a payload only starts
    // after one, which also avoids template braces inside URLs/paths.
    if (!/\s/.test(text[i - 1])) continue;
    if (++candidates > MAX_TRAILING_CANDIDATES) break;

    const prefix = text.slice(0, i).trim();
    if (prefix === "") continue;
    const tail = text.slice(i).trimEnd();

    if (char === "<") {
      if (looksLikeMarkup(tail)) {
        const markup = markupResult(tail);
        return { ...markup, prefix };
      }
      continue;
    }

    const parsed = tryPrettyJson(tail);
    if (parsed.ok) return payloadResult("json", parsed.pretty, prefix);
  }
  return null;
}
