import { finishImport, type ImportParseResult, type ImportWarning, warn } from "./model";
import { harEntriesToRequests } from "./har";

/** `[code, message]` pairs returned by curlconverter. */
export type CurlWarnings = [string, string][];

/** Injectable curlconverter facade (tests pass a stub). */
export type CurlToHar = (input: string) => [harJson: string, warnings: CurlWarnings];

/** The WASM parser could not be loaded (missing assets / unsupported env). */
class CurlRuntimeError extends Error {}

let cachedConverter: CurlToHar | null = null;

async function defaultConverter(): Promise<CurlToHar> {
  if (cachedConverter) return cachedConverter;
  try {
    const mod = await import("curlconverter");
    cachedConverter = (input) => mod.toHarStringWarn(input);
    return cachedConverter;
  } catch (error) {
    throw new CurlRuntimeError(String(error));
  }
}

/**
 * Normalize shell dialect differences that the Bash parser would reject.
 * This only rewrites continuations/command names; curl arguments are still
 * parsed exclusively by curlconverter.
 */
export function normalizeCurlInput(text: string): string {
  return (
    text
      .replace(/^\uFEFF/, "")
      .replace(/\r\n?/g, "\n")
      // cmd.exe line continuation (`^`) and PowerShell's backtick.
      .replace(/\^[ \t]*\n/g, "\\\n")
      .replace(/`[ \t]*\n/g, "\\\n")
      // Windows uses curl.exe; the Bash parser looks for `curl`.
      .replace(/(^|[\n;&|])([ \t]*)curl\.exe\b/gi, "$1$2curl")
  );
}

function libraryWarnings(pairs: CurlWarnings, warnings: ImportWarning[]): void {
  for (const [code, message] of pairs) {
    warn(warnings, "curlWarning", undefined, `${code}: ${message}`);
  }
}

/**
 * Import one or more cURL commands.
 *
 * curlconverter emits HAR as an intermediate: unlike its JSON generator it
 * keeps every request and every URL, preserves header order/duplicates and
 * carries the raw body. `toHarStringWarn` understands Bash scripts, so
 * multiple commands / `--next` / multiple URLs work without a custom
 * splitter.
 */
export async function parseCurl(text: string, converter?: CurlToHar): Promise<ImportParseResult> {
  const input = text.replace(/^\uFEFF/, "").trim();
  if (input === "") {
    return { ok: false, error: { code: "emptyInput" } };
  }

  let convert: CurlToHar;
  if (converter) {
    convert = converter;
  } else {
    try {
      convert = await defaultConverter();
    } catch (error) {
      return {
        ok: false,
        error: {
          code: "curlRuntimeMissing",
          detail: error instanceof Error ? error.message : String(error),
        },
      };
    }
  }

  let harJson: string;
  let pairs: CurlWarnings;
  try {
    [harJson, pairs] = convert(normalizeCurlInput(input));
  } catch (error) {
    return {
      ok: false,
      error: {
        code: "curlParseFailed",
        detail: error instanceof Error ? error.message : String(error),
      },
    };
  }

  const warnings: ImportWarning[] = [];
  libraryWarnings(pairs, warnings);

  let doc: unknown;
  try {
    doc = JSON.parse(harJson);
  } catch (error) {
    return {
      ok: false,
      error: {
        code: "curlParseFailed",
        detail: `unexpected converter output: ${String(error)}`,
      },
    };
  }

  const requests = harEntriesToRequests(doc, warnings, { fromCurl: true });
  if (requests === null) {
    return {
      ok: false,
      error: {
        code: "curlParseFailed",
        detail: "unexpected converter output (missing HAR entries)",
      },
    };
  }

  // curlconverter reports `-d @file` as unsafe-data; the request survives
  // without its body (buildBody omits text beginning with `@`).
  return finishImport({
    source: "curl",
    title: "curl-import",
    requests,
    warnings,
  });
}
