import {
  type ImportedRequest,
  type ImportWarning,
  warn,
} from "./model";

/** `.http` append position (mirrors the persisted setting). */
export type AppendPosition = "head" | "tail";

const BOM = "\uFEFF";

/** Header names must be RFC 7230 tokens; anything else would break parsing. */
const HEADER_NAME_RE = /^[!#$%&'*+\-.^_`|~0-9A-Za-z]+$/;

/** Body lines the Rust parser interprets as structure rather than content. */
const BODY_SEPARATOR_RE = /^\s*###/;
const BODY_DIRECTIVE_RE = /^\s*>/;
const BODY_FILE_REF_RE = /^\s*<\s+\S/;
const BODY_COMMENT_RE = /^\s*(?:#|\/\/)/;

/** Detect the dominant line ending of an existing buffer. */
export function detectEol(text: string): "\n" | "\r\n" {
  const newline = text.indexOf("\n");
  if (newline > 0 && text[newline - 1] === "\r") return "\r\n";
  return "\n";
}

function toEol(text: string, eol: string): string {
  return text.replace(/\r\n|\r/g, "\n").replace(/\n/g, eol);
}

/**
 * Make a request name safe for the `### name` heading: one line, trimmed.
 * Empty names fall back to the method and URL path.
 */
export function sanitizeRequestName(
  name: string | null | undefined,
  method: string,
  url: string,
): string {
  // Strip CR/LF plus Unicode line/paragraph separators.
  const single = (name ?? "").replace(/[\r\n\u2028\u2029]+/g, " ").trim();
  if (single) return single;
  try {
    const parsed = new URL(url);
    const path = `${parsed.pathname}${parsed.search}`;
    return `${method.toUpperCase()} ${path === "/" ? parsed.host : path}`;
  } catch {
    return `${method.toUpperCase()} ${url}`.trim();
  }
}

/**
 * Make a collection/document title safe as a Windows file stem. Path
 * separators become dashes (a title must never create directories).
 */
export function sanitizeFileStem(title: string | null | undefined): string {
  const cleaned = (title ?? "")
    .replace(/[\u0000-\u001f\u007f]/g, "")
    .replace(/[<>:"/\\|?*]/g, "-")
    .replace(/\s+/g, " ")
    .replace(/^[.\s]+|[.\s]+$/g, "")
    .slice(0, 80)
    .trim();
  return cleaned || "imported";
}

/** Make duplicate request names unambiguous (`Name`, `Name (2)`, …). */
function uniqueNames(requests: ImportedRequest[]): string[] {
  const seen = new Map<string, number>();
  return requests.map((request) => {
    const base = sanitizeRequestName(
      request.name,
      request.method,
      request.url,
    );
    const count = (seen.get(base) ?? 0) + 1;
    seen.set(base, count);
    return count === 1 ? base : `${base} (${count})`;
  });
}

function cleanHeaders(
  request: ImportedRequest,
  warnings: ImportWarning[],
): [string, string][] {
  const out: [string, string][] = [];
  for (const [rawName, rawValue] of request.headers) {
    const name = rawName.trim();
    if (!HEADER_NAME_RE.test(name)) {
      warn(warnings, "headerDropped", {
        request: request.name,
        header: rawName,
      });
      continue;
    }
    if (name.toLowerCase() === "content-length") {
      warn(warnings, "headerDropped", {
        request: request.name,
        header: name,
      });
      continue;
    }
    const value = rawValue.replace(/[\r\n]+/g, " ").trim();
    if (value !== rawValue.trim()) {
      warn(warnings, "headerSanitized", {
        request: request.name,
        header: name,
      });
    }
    // Empty header values are legal (`Name:`); keep them.
    out.push([name, value]);
  }
  return out;
}

function checkBody(
  body: string,
  request: ImportedRequest,
  warnings: ImportWarning[],
): string {
  const normalized = body.replace(/\r\n|\r/g, "\n").replace(/\n+$/, "");
  const lines = normalized.split("\n");
  let firstContent = true;
  let warnedDirective = false;
  let warnedComment = false;
  let warnedFileRef = false;
  for (const line of lines) {
    if (line.trim() === "") continue;
    if (BODY_SEPARATOR_RE.test(line)) {
      warn(warnings, "bodyDirectiveConflict", {
        request: request.name,
        token: "###",
      });
    } else if (BODY_DIRECTIVE_RE.test(line)) {
      if (!warnedDirective) {
        warn(warnings, "bodyDirectiveConflict", {
          request: request.name,
          token: ">",
        });
        warnedDirective = true;
      }
    } else if (BODY_FILE_REF_RE.test(line)) {
      if (!warnedFileRef) {
        warn(warnings, "bodyDirectiveConflict", {
          request: request.name,
          token: "< file",
        });
        warnedFileRef = true;
      }
    } else if (firstContent && BODY_COMMENT_RE.test(line)) {
      // The Rust parser strips comments before the body starts.
      if (!warnedComment) {
        warn(warnings, "bodyDirectiveConflict", {
          request: request.name,
          token: "#",
        });
        warnedComment = true;
      }
    }
    firstContent = false;
  }
  return normalized;
}

/**
 * Render imported requests as an `.http` document.
 *
 * Structure mirrors `crates/httpc-core/src/parser.rs`: `### name`, the
 * request line, headers, one blank line, then the raw body; blocks are
 * separated by exactly one blank line and the file ends with one newline.
 * Conflicts that the format cannot represent are reported as warnings
 * instead of silently altering the body.
 */
export function renderImportedHttp(
  requests: ImportedRequest[],
  eol: string = "\n",
): { text: string; warnings: ImportWarning[] } {
  const warnings: ImportWarning[] = [];
  const names = uniqueNames(requests);
  const blocks: string[] = [];

  requests.forEach((request, index) => {
    const url = request.url.trim();
    if (!url) {
      warn(warnings, "emptyUrl", { request: names[index] });
      return;
    }
    const method = (request.method || "GET").trim().toUpperCase();
    const lines = [`### ${names[index]}`, `${method} ${url}`];
    for (const [name, value] of cleanHeaders(request, warnings)) {
      lines.push(value === "" ? `${name}:` : `${name}: ${value}`);
    }
    const body = request.body
      ? checkBody(request.body, request, warnings)
      : "";
    let block = lines.join(eol);
    if (body !== "") {
      block += eol + eol + toEol(body, eol);
    }
    blocks.push(block);
  });

  if (blocks.length === 0) return { text: "", warnings };
  return { text: blocks.join(eol + eol) + eol, warnings };
}

/**
 * Splice generated requests into an existing buffer, preserving the
 * existing content verbatim (including its EOLs and BOM). `incoming` is
 * normalized to `eol`; head insertion keeps the BOM first.
 */
export function appendHttpText(
  existing: string,
  incoming: string,
  position: AppendPosition,
  eol: string = "\n",
): string {
  const normalizedIncoming = toEol(incoming, eol).trimEnd();
  if (normalizedIncoming === "") return existing;

  const bom = existing.startsWith(BOM) ? BOM : "";
  const base = bom ? existing.slice(1) : existing;
  const block = normalizedIncoming + eol;

  if (base.trim() === "") return bom + block;
  if (position === "head") {
    return bom + block + eol + base;
  }
  const trimmed = base.replace(/[ \t]*[\r\n]+$/, "");
  return bom + trimmed + eol + eol + block;
}
