import i18n from "../i18n";
import { tryPrettyJson } from "../format";

/**
 * Pure body formatters for `.http` request bodies. The Rust sender
 * percent-encodes form bodies at send time, so formatting here only
 * rewrites the human-readable layout and must never encode values.
 */

export type HttpBodyKind = "json" | "form" | "xml" | "unknown";

export type BodyFormatResult =
  | { ok: true; text: string }
  | { ok: false; reason: string };

/** Pretty-print JSON with 2 spaces. */
export function formatJsonBody(text: string): BodyFormatResult {
  const parsed = tryPrettyJson(text);
  if (!parsed.ok) {
    return {
      ok: false,
      reason: i18n.t("editor.formatter.invalidJson"),
    };
  }
  return { ok: true, text: parsed.pretty };
}

/** FORM_RE: `key=value` segments joined by `&`, no whitespace. */
const FORM_RE = /^[^\s&=]+=[^\s&]*(?:&[^\s&=]+=[^\s&]*)*$/;

/**
 * Rewrite an IDEA-style form body as one `key = value` per line with a
 * trailing ` &` separator (the Rust parser accepts both layouts).
 * Values stay raw; empty segments are dropped.
 */
export function formatFormBody(text: string, eol: string): BodyFormatResult {
  const segments = text
    .split("&")
    .map((segment) => segment.trim())
    .filter((segment) => segment !== "");
  if (segments.length === 0) {
    return { ok: false, reason: i18n.t("editor.formatter.emptyForm") };
  }
  const lines = segments.map((segment) => {
    const eq = segment.indexOf("=");
    if (eq < 0) return `${segment.trim()} =`;
    const key = segment.slice(0, eq).trim();
    const value = segment.slice(eq + 1).trim();
    return value === "" ? `${key} =` : `${key} = ${value}`;
  });
  return { ok: true, text: lines.join(` &${eol}`) };
}

const JSON_TYPES = new Set(["application/json", "text/json"]);
const XML_TYPES = new Set(["application/xml", "text/xml"]);

function isJsonType(type: string): boolean {
  return JSON_TYPES.has(type) || type.endsWith("+json");
}

function isXmlType(type: string): boolean {
  return XML_TYPES.has(type) || type.endsWith("+xml");
}

/**
 * Pick a formatter from the request's `Content-Type` values; sniff only
 * when no content type decides it. `text/html` is deliberately left
 * unsupported for request bodies (external `.html` files use Monaco).
 */
export function classifyBody(
  text: string,
  contentTypes: string[],
): { kind: HttpBodyKind; skip: string | null } {
  const types = contentTypes.map((type) => type.trim().toLowerCase());
  if (
    types.some((type) => type.startsWith("application/x-www-form-urlencoded"))
  ) {
    return { kind: "form", skip: null };
  }
  if (types.some(isJsonType)) return { kind: "json", skip: null };
  if (types.some(isXmlType)) return { kind: "xml", skip: null };
  if (types.some((type) => type === "text/html" || type === "application/xhtml+xml")) {
    return { kind: "unknown", skip: i18n.t("editor.formatter.htmlUnsupported") };
  }

  const trimmed = text.trim();
  if (trimmed.startsWith("{") || trimmed.startsWith("[")) {
    return { kind: "json", skip: null };
  }
  if (trimmed.startsWith("<")) return { kind: "xml", skip: null };
  if (FORM_RE.test(trimmed)) return { kind: "form", skip: null };
  return { kind: "unknown", skip: i18n.t("editor.formatter.unknownBody") };
}
