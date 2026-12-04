import type { JSONSchema } from "monaco-yaml";

/**
 * Schema for directory header-rule files (`.headers.yml|yaml|json|toml`).
 *
 * Mirrors the Rust loader in `crates/httpc-core/src/header_rules.rs`:
 * an optional top-level `headers` map plus an optional `rules` list;
 * each rule has optional `method`, `url`, `override` and `headers`.
 * Header values are scalar (string/number/boolean/null) and support
 * `{{variables}}`; custom header names are allowed.
 *
 * The same schema drives Monaco's JSON service and monaco-yaml, so a
 * single source keeps completion and diagnostics consistent.
 */

/**
 * Common header names offered as completions. Keep in sync with
 * `header_completions` in `crates/httpc-core/src/analyze.rs` (22 names).
 * This is intentionally a display/completion list only: validation
 * accepts any valid HTTP header name.
 */
export const KNOWN_HEADERS: string[] = [
  "Accept",
  "Accept-Encoding",
  "Accept-Language",
  "Authorization",
  "Cache-Control",
  "Connection",
  "Content-Encoding",
  "Content-Length",
  "Content-Type",
  "Cookie",
  "Host",
  "If-Match",
  "If-None-Match",
  "Origin",
  "Pragma",
  "Proxy-Authorization",
  "Range",
  "Referer",
  "Retry-After",
  "User-Agent",
  "X-Forwarded-For",
  "X-Request-Id",
];

/** Methods offered as completions. The loader accepts any non-empty
 *  method, so this list is a hint, not a validation constraint. */
export const HTTP_METHODS: string[] = [
  "GET",
  "POST",
  "PUT",
  "DELETE",
  "PATCH",
  "HEAD",
  "OPTIONS",
  "TRACE",
  "PURGE",
];

const KNOWN_HEADER_SET = new Set(KNOWN_HEADERS.map((name) => name.toLowerCase()));

/** True when `name` is one of the common headers above (trimmed, case-insensitive). */
export function isKnownHeader(name: string): boolean {
  return KNOWN_HEADER_SET.has(name.trim().toLowerCase());
}

/** Identifier used by both language services for this schema. */
export const HEADERS_SCHEMA_URI = "httpc://schemas/headers-rules.json";

function scalarSchema(): JSONSchema {
  return {
    description: "Header value; supports {{variables}}.",
    anyOf: [{ type: "string" }, { type: "number" }, { type: "boolean" }, { type: "null" }],
  };
}

function headersSchema(): JSONSchema {
  const properties: Record<string, JSONSchema> = {};
  for (const name of KNOWN_HEADERS) properties[name] = scalarSchema();
  return {
    type: "object",
    description: "Headers injected into every matching request.",
    properties,
    additionalProperties: scalarSchema(),
    // HTTP header-name grammar: any token, so custom headers stay valid.
    propertyNames: { pattern: "^[!#$%&'*+\\-.^_`|~0-9A-Za-z]+$" },
  };
}

function methodNameSchema(): JSONSchema {
  return {
    // `anyOf` (not `enum`) keeps custom methods like PROPFIND valid while
    // still offering the common ones as completions.
    anyOf: [{ enum: [...HTTP_METHODS] }, { type: "string", minLength: 1 }],
  };
}

function ruleSchema(): JSONSchema {
  return {
    type: "object",
    description: "One conditional header rule.",
    additionalProperties: false,
    properties: {
      method: {
        description: "Only apply to these HTTP methods (string or list).",
        anyOf: [methodNameSchema(), { type: "array", minItems: 1, items: methodNameSchema() }],
      },
      url: {
        type: "string",
        description: "Only apply when this regex matches the final URL (unanchored).",
      },
      override: {
        type: "boolean",
        description: "Replace same-named request headers instead of filling gaps.",
      },
      headers: { $ref: "#/definitions/headers" },
    },
  };
}

export const HEADERS_SCHEMA: JSONSchema = {
  $schema: "http://json-schema.org/draft-07/schema#",
  title: "httpc directory header rules",
  description:
    "Headers applied to every .http request below this directory. Nearer files win; request-declared headers win unless override is true.",
  type: "object",
  additionalProperties: false,
  properties: {
    headers: { $ref: "#/definitions/headers" },
    rules: {
      type: "array",
      description: "Conditional header rules, applied in file order.",
      items: { $ref: "#/definitions/rule" },
    },
  },
  definitions: {
    headers: headersSchema(),
    rule: ruleSchema(),
  },
};
