/**
 * Format-neutral model shared by every importer.
 *
 * Importers only produce this model and warning/error codes; rendering to
 * `.http` text and translating messages happen in `renderHttp.ts` and the
 * dialog. Keeping translations out of the converters makes them pure and
 * cheap to unit-test.
 */

export type ImportSource = "curl" | "postman" | "openapi" | "har";

/** One request extracted from an external format. */
export interface ImportedRequest {
  name: string;
  method: string;
  url: string;
  headers: [string, string][];
  body: string | null;
}

/** A Postman/OpenAPI variable that has a concrete value. */
export interface ImportedVariable {
  name: string;
  value: string;
  /** Postman marks secret variables with `type: "secret"`. */
  secret: boolean;
}

export type ImportWarningCode =
  | "curlWarning"
  | "unsupportedAuth"
  | "scriptsIgnored"
  | "multipartSkipped"
  | "fileBodySkipped"
  | "binaryBodySkipped"
  | "formValueAmpersand"
  | "bodyDirectiveConflict"
  | "secretVariables"
  | "externalRef"
  | "missingServer"
  | "securityPlaceholder"
  | "deprecatedOperation"
  | "pathParameter"
  | "headerDropped"
  | "headerSanitized"
  | "emptyUrl"
  | "unsupportedMedia"
  | "parameterStyle";
// Note: keep this union in sync with `WARNING_KEYS` in warnings.ts.

export interface ImportWarning {
  code: ImportWarningCode;
  params?: Record<string, string | number>;
  /** Untranslated library detail (curlconverter messages, YAML errors). */
  detail?: string;
}

export type ImportErrorCode =
  | "emptyInput"
  | "invalidJson"
  | "invalidYaml"
  | "unrecognizedFormat"
  | "apifoxNative"
  | "sourceMismatch"
  | "noRequests"
  | "curlParseFailed"
  | "curlRuntimeMissing"
  | "invalidDocument";

export interface ImportError {
  code: ImportErrorCode;
  detail?: string;
}

export interface ImportResult {
  source: ImportSource;
  /** Suggested file name stem (no extension). */
  title: string;
  requests: ImportedRequest[];
  /** Variables with non-empty values, nearest definition wins. */
  variables: ImportedVariable[];
  /** Every `{{name}}` referenced by the generated requests, sorted. */
  variableRefs: string[];
  warnings: ImportWarning[];
}

export type ImportParseResult =
  | { ok: true; result: ImportResult }
  | { ok: false; error: ImportError };

const VARIABLE_RE = /\{\{\s*([^{}]+?)\s*\}\}/g;

/** All distinct `{{variable}}` names in URLs, headers and bodies. */
export function collectVariableRefs(requests: ImportedRequest[]): string[] {
  const names = new Set<string>();
  const scan = (text: string) => {
    for (const match of text.matchAll(VARIABLE_RE)) {
      names.add(match[1].trim());
    }
  };
  for (const request of requests) {
    scan(request.url);
    for (const [name, value] of request.headers) {
      scan(name);
      scan(value);
    }
    if (request.body) scan(request.body);
  }
  return [...names].sort((a, b) => a.localeCompare(b));
}

function warningKey(warning: ImportWarning): string {
  return JSON.stringify([
    warning.code,
    warning.params ?? {},
    warning.detail ?? "",
  ]);
}

/** Deduplicate warnings while keeping their original order. */
export function dedupeWarnings(warnings: ImportWarning[]): ImportWarning[] {
  const seen = new Set<string>();
  return warnings.filter((warning) => {
    const key = warningKey(warning);
    if (seen.has(key)) return false;
    seen.add(key);
    return true;
  });
}

/**
 * Assemble a successful result (or the `noRequests` error). Importers route
 * every success through this so variable refs and warning de-duplication are
 * consistent.
 */
export function finishImport(args: {
  source: ImportSource;
  title: string;
  requests: ImportedRequest[];
  variables?: ImportedVariable[];
  warnings?: ImportWarning[];
}): ImportParseResult {
  if (args.requests.length === 0) {
    return { ok: false, error: { code: "noRequests" } };
  }
  return {
    ok: true,
    result: {
      source: args.source,
      title: args.title,
      requests: args.requests,
      variables: args.variables ?? [],
      variableRefs: collectVariableRefs(args.requests),
      warnings: dedupeWarnings(args.warnings ?? []),
    },
  };
}

/** Throw-free helper for importers that need to append warnings inline. */
export function warn(
  warnings: ImportWarning[],
  code: ImportWarningCode,
  params?: Record<string, string | number>,
  detail?: string,
): void {
  warnings.push({ code, params, detail });
}
