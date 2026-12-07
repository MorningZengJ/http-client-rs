import i18n from "../i18n";
import { classifyBody, type BodyFormatResult, type HttpBodyKind } from "./bodyFormat";

/**
 * Structural + body formatter for `.http` / `.rest` buffers.
 *
 * Mirrors the subset of `crates/httpc-core/src/parser.rs` needed to
 * find request/header/body spans, then:
 *  - normalizes structural blank lines and headers (see README),
 *  - formats each body run (JSON / form / XML) through a caller-supplied
 *    formatter (XML loading is async, so this module stays dependency-free),
 *  - reports foldable `<>` groups so the editor can collapse them.
 *
 * Pure: no `monaco-editor` import, testable in the Node vitest
 * environment.
 */

export interface HttpSelection {
  startLine: number;
  startColumn: number;
  endLine: number;
  endColumn: number;
}

export interface HttpRunEdit {
  /** 1-based first line of the body run. */
  startLine: number;
  /** 1-based last line of the body run. */
  endLine: number;
  text: string;
}

export interface HttpSkip {
  line: number;
  reason: string;
}

export type HttpRunFormatter = (
  text: string,
  kind: Exclude<HttpBodyKind, "unknown">,
  eol: string,
) => BodyFormatResult | Promise<BodyFormatResult>;

export interface HttpFormatResult {
  mode: "whole" | "blocks" | "body" | "none";
  /** Full replacement text for `whole`/`blocks`; `null` in other modes. */
  content: string | null;
  /** Targeted body edits for `body` mode. */
  edits: HttpRunEdit[];
  /** 1-based group start lines in the NEW content. */
  foldLines: number[];
  skipped: HttpSkip[];
  errors: HttpSkip[];
  /** Reason when nothing could be formatted. */
  message: string | null;
}

interface RawRun {
  start: number;
  end: number;
  rawLines: string[];
  kind: HttpBodyKind;
  skip: string | null;
}

interface RawBlock {
  start: number;
  end: number;
  heading: number | null;
  requestLine: number | null;
  headerLines: number[];
  bodyMarker: number | null;
  bodyStart: number | null;
  bodyEnd: number | null;
  runs: RawRun[];
  error: string | null;
  /** Contains `< {% ... %}` / `> {% ... %}`; preserve the block verbatim. */
  hasScripts: boolean;
  /** WebSocket/GraphQL body: protocol frames or a query, not JSON/form. */
  opaqueBody: boolean;
}

interface RefGroup {
  /** 0-based line index in the rendered block/body. */
  start: number;
  length: number;
}

const REF_RE = /^\s*<>\s+\S/;
const FILE_REF_RE = /^\s*<\s+\S/;
/** UTF-8 BOM kept on the first line; mirrored from `parser.rs`'s BOM strip. */
const BOM = String.fromCharCode(0xfeff);

const isBlank = (line: string) => line.trim() === "";
const trimEnd = (line: string) => line.replace(/\s+$/, "");
const isRefLine = (line: string) => REF_RE.test(line);
const isFileRefLine = (line: string) => FILE_REF_RE.test(line);

function isComment(line: string): boolean {
  const trimmed = line.trimStart();
  return trimmed.startsWith("#") || trimmed.startsWith("//");
}

/** `>> path` — response save directive. */
function isSaveDirective(line: string): boolean {
  const trimmed = line.trimStart();
  if (!trimmed.startsWith(">>")) return false;
  return trimmed.slice(2).trim() !== "";
}

/** `<> path` — pure response reference. */
function isResponseReference(line: string): boolean {
  return isRefLine(line);
}

/** `> name = source` — variable extraction (not `>>`, not `> {%`). */
function isExtractDirective(line: string): boolean {
  const trimmed = line.trimStart();
  if (!trimmed.startsWith(">") || trimmed.startsWith(">>")) return false;
  const rest = trimmed.slice(1).trim();
  if (rest.startsWith("{%")) return false;
  const eq = rest.indexOf("=");
  if (eq < 0) return false;
  return rest.slice(0, eq).trim() !== "" && rest.slice(eq + 1).trim() !== "";
}

/** `< {% ... %}` / `> {% ... %}` / `={% ... %}` opener, mirroring the Rust parser. */
function scriptStart(line: string): "pre" | "response" | "common" | null {
  const trimmed = line.trimStart();
  let kind: "pre" | "response" | "common";
  let rest: string;
  if (trimmed.startsWith("<") && !trimmed.startsWith("<>")) {
    kind = "pre";
    rest = trimmed.slice(1);
  } else if (trimmed.startsWith(">") && !trimmed.startsWith(">>")) {
    kind = "response";
    rest = trimmed.slice(1);
  } else if (trimmed.startsWith("=") && !trimmed.startsWith("==")) {
    kind = "common";
    rest = trimmed.slice(1);
  } else {
    return null;
  }
  if (!rest.trimStart().startsWith("{%")) return null;
  return kind;
}

/** Index of the line closing the script opened at `start` (or EOF). */
function scriptEnd(lines: string[], start: number): number {
  const trimmed = lines[start].trimStart();
  const rest = trimmed.slice(1);
  if (rest.trimStart().slice(2).trimEnd().endsWith("%}")) return start;
  for (let i = start + 1; i < lines.length; i += 1) {
    if (lines[i].trimEnd().endsWith("%}")) return i;
  }
  return lines.length - 1;
}

function isStructuralDirective(line: string): boolean {
  return isSaveDirective(line) || isResponseReference(line) || isExtractDirective(line);
}

/** Comments and directives the parser drops before/inside the body. */
function isConsumedLine(line: string): boolean {
  return isComment(line) || isStructuralDirective(line);
}

function startsWithUnsupportedDirective(line: string): boolean {
  return line.trimStart().startsWith(">");
}

function isMisplacedInHeader(line: string): boolean {
  const trimmed = line.trimStart();
  return (trimmed.startsWith("<") && /^\s*<\s/.test(line)) || startsWithUnsupportedDirective(line);
}

/** Split content into logical lines, remembering whether it ended with an EOL. */
function splitLines(content: string): { lines: string[]; finalNewline: boolean } {
  const match = content.match(/(\r\n|\r|\n)$/);
  const stripped = match ? content.slice(0, content.length - match[0].length) : content;
  return {
    lines: stripped === "" ? [] : stripped.split(/\r\n|\r|\n/),
    finalNewline: match !== null,
  };
}

function splitFormattedText(text: string): string[] {
  const lines = text.replace(/\r\n|\r/g, "\n").split("\n");
  while (lines.length > 0 && lines[lines.length - 1] === "") lines.pop();
  return lines;
}

function normalizeHeader(line: string): string {
  const trimmed = trimEnd(line);
  const colon = trimmed.indexOf(":");
  if (colon < 0) return trimmed;
  const name = trimmed.slice(0, colon).trim();
  if (name === "") return trimmed;
  const value = trimmed.slice(colon + 1).trim();
  return value === "" ? `${name}:` : `${name}: ${value}`;
}

function parseBlock(lines: string[], start: number, end: number, heading: number | null): RawBlock {
  const block: RawBlock = {
    start,
    end,
    heading,
    requestLine: null,
    headerLines: [],
    bodyMarker: null,
    bodyStart: null,
    bodyEnd: null,
    runs: [],
    error: null,
    hasScripts: false,
    opaqueBody: false,
  };

  // Phase 1: skip blanks/comments/directives, then find the request line.
  const noteScript = (index: number): number => {
    block.hasScripts = true;
    return scriptEnd(lines, index);
  };
  let i = heading !== null ? heading + 1 : start;
  while (i < end) {
    if (scriptStart(lines[i]) !== null) {
      i = noteScript(i) + 1;
      continue;
    }
    if (isBlank(lines[i]) || isConsumedLine(lines[i])) {
      i += 1;
      continue;
    }
    if (isMisplacedInHeader(lines[i])) {
      block.error = i18n.t("editor.format.line", {
        line: i + 1,
        reason: i18n.t("editor.formatter.misplacedFileRefBeforeRequest"),
      });
      return block;
    }
    break;
  }
  if (i >= end) return block;
  block.requestLine = i;
  // WebSocket frames (`===`) and GraphQL queries are protocol data, not
  // JSON/form bodies; preserve them instead of reporting an unknown body.
  block.opaqueBody = /^(WEBSOCKET|GRAPHQL)\b/i.test(lines[i].trimStart());
  i += 1;

  // Phase 2: headers until the first blank line.
  while (i < end) {
    if (scriptStart(lines[i]) !== null) {
      i = noteScript(i) + 1;
      continue;
    }
    if (isBlank(lines[i])) {
      block.bodyMarker = i;
      break;
    }
    if (isConsumedLine(lines[i])) {
      i += 1;
      continue;
    }
    if (isMisplacedInHeader(lines[i])) {
      block.error = i18n.t("editor.format.line", {
        line: i + 1,
        reason: i18n.t("editor.formatter.misplacedFileRefInHeader"),
      });
      return block;
    }
    const colon = lines[i].indexOf(":");
    const name = colon < 0 ? "" : lines[i].slice(0, colon).trim();
    if (colon < 0 || name === "") {
      block.error = i18n.t("editor.format.line", {
        line: i + 1,
        reason: i18n.t("editor.formatter.missingHeader"),
      });
      return block;
    }
    block.headerLines.push(i);
    i += 1;
  }
  if (block.bodyMarker === null) return block;

  // Body-section start: skip blanks/comments/directives.
  let bodyFirst = block.bodyMarker + 1;
  while (bodyFirst < end) {
    if (scriptStart(lines[bodyFirst]) !== null) {
      bodyFirst = noteScript(bodyFirst) + 1;
      continue;
    }
    if (!isBlank(lines[bodyFirst]) && !isConsumedLine(lines[bodyFirst])) break;
    bodyFirst += 1;
  }
  if (bodyFirst >= end) return block;
  if (startsWithUnsupportedDirective(lines[bodyFirst])) {
    block.error = i18n.t("editor.format.line", {
      line: bodyFirst + 1,
      reason: i18n.t("editor.formatter.unsupportedDirective"),
    });
    return block;
  }
  block.bodyStart = bodyFirst;

  let last = end - 1;
  while (last >= bodyFirst && isBlank(lines[last])) last -= 1;
  block.bodyEnd = last;
  if (block.opaqueBody) return block;

  const contentTypes: string[] = [];
  for (const header of block.headerLines) {
    const line = lines[header];
    const colon = line.indexOf(":");
    if (line.slice(0, colon).trim().toLowerCase() !== "content-type") continue;
    const value = line
      .slice(colon + 1)
      .split(";")[0]
      .trim()
      .toLowerCase();
    if (value !== "") contentTypes.push(value);
  }

  const pushRun = (from: number, to: number) => {
    while (to >= from && isBlank(lines[to])) to -= 1;
    if (to < from) return;
    const rawLines = lines.slice(from, to + 1);
    const fileRef = rawLines.some(isFileRefLine);
    const classified = fileRef
      ? { kind: "unknown" as const, skip: i18n.t("editor.formatter.fileRefSkipped") }
      : classifyBody(rawLines.join("\n"), contentTypes);
    block.runs.push({
      start: from,
      end: to,
      rawLines,
      kind: classified.kind,
      skip: classified.skip,
    });
  };

  let runStart = -1;
  for (let k = bodyFirst; k <= last; k += 1) {
    if (scriptStart(lines[k]) !== null) {
      if (runStart >= 0) {
        pushRun(runStart, k - 1);
        runStart = -1;
      }
      k = noteScript(k);
      continue;
    }
    if (isStructuralDirective(lines[k])) {
      if (runStart >= 0) {
        pushRun(runStart, k - 1);
        runStart = -1;
      }
    } else if (runStart < 0) {
      runStart = k;
    }
  }
  if (runStart >= 0) pushRun(runStart, last);

  return block;
}

function parseBlocks(lines: string[]): RawBlock[] {
  const blocks: RawBlock[] = [];
  let start = 0;
  let heading: number | null = null;
  let i = 0;
  while (i <= lines.length) {
    // A `###` inside a `{% ... %}` block is JavaScript, not a separator.
    if (i < lines.length && scriptStart(lines[i]) !== null) {
      i = scriptEnd(lines, i) + 1;
      continue;
    }
    const separator = i < lines.length && lines[i].startsWith("###");
    if (!separator && i < lines.length) {
      i += 1;
      continue;
    }
    if (i > start || heading !== null) {
      blocks.push(parseBlock(lines, start, i, heading));
    }
    if (separator) {
      start = i;
      heading = i;
    }
    i += 1;
  }
  return blocks;
}

function countTrailingBlanks(lines: string[], start: number, end: number): number {
  let count = 0;
  for (let i = end - 1; i >= start && isBlank(lines[i]); i -= 1) count += 1;
  return count;
}

function blockHasContent(block: RawBlock, lines: string[]): boolean {
  if (block.requestLine !== null) return true;
  const from = block.heading !== null ? block.heading + 1 : block.start;
  for (let i = from; i < block.end; i += 1) {
    if (!isBlank(lines[i])) return true;
  }
  return false;
}

/**
 * Inside a body section: drop leading/trailing blanks, merge `<>` lines
 * separated only by blanks, and put exactly one blank above/below each
 * contiguous `<>` group. Returns group positions relative to the result.
 */
function normalizeBodySection(raw: string[]): {
  lines: string[];
  refGroups: RefGroup[];
} {
  let first = 0;
  while (first < raw.length && raw[first] === "") first += 1;
  let last = raw.length;
  while (last > first && raw[last - 1] === "") last -= 1;
  const body = raw.slice(first, last);

  // Merge blank lines that sit strictly between two `<>` lines.
  const merged: string[] = [];
  for (let i = 0; i < body.length;) {
    if (body[i] === "") {
      let j = i;
      while (j < body.length && body[j] === "") j += 1;
      const prevRef = merged.length > 0 && isRefLine(merged[merged.length - 1]);
      const nextRef = j < body.length && isRefLine(body[j]);
      if (!(prevRef && nextRef)) merged.push(...body.slice(i, j));
      i = j;
    } else {
      merged.push(body[i]);
      i += 1;
    }
  }

  const out: string[] = [];
  const refGroups: RefGroup[] = [];
  for (let i = 0; i < merged.length;) {
    if (!isRefLine(merged[i])) {
      out.push(merged[i]);
      i += 1;
      continue;
    }
    let j = i;
    while (j + 1 < merged.length && isRefLine(merged[j + 1])) j += 1;
    while (out.length > 0 && out[out.length - 1] === "") out.pop();
    if (out.length > 0) out.push("");
    const groupStart = out.length;
    for (let k = i; k <= j; k += 1) out.push(merged[k]);
    refGroups.push({ start: groupStart, length: j - i + 1 });
    i = j + 1;
    while (i < merged.length && merged[i] === "") i += 1;
    if (i < merged.length) out.push("");
  }
  return { lines: out, refGroups };
}

function renderBlock(
  block: RawBlock,
  lines: string[],
  formatted: Map<number, string[]>,
  lastInFile: boolean,
): { lines: string[]; refGroups: RefGroup[] } {
  // A block that does not parse, or contains handler scripts, is
  // preserved verbatim: script internals are opaque to the formatter.
  if (block.error !== null || block.requestLine === null || block.hasScripts) {
    return { lines: lines.slice(block.start, block.end), refGroups: [] };
  }

  const out: string[] = [];
  if (block.heading !== null) out.push(trimEnd(lines[block.heading]));

  const contentStart = block.heading !== null ? block.heading + 1 : block.start;
  for (let i = contentStart; i < block.requestLine; i += 1) {
    if (isBlank(lines[i])) continue;
    out.push(trimEnd(lines[i]));
  }
  out.push(trimEnd(lines[block.requestLine]));

  const headerEnd = block.bodyMarker ?? block.end;
  const headerSet = new Set(block.headerLines);
  for (let i = block.requestLine + 1; i < headerEnd; i += 1) {
    out.push(headerSet.has(i) ? normalizeHeader(lines[i]) : trimEnd(lines[i]));
  }

  let refGroups: RefGroup[] = [];
  if (block.bodyMarker !== null) {
    const runAt = new Map<number, RawRun>();
    for (const run of block.runs) runAt.set(run.start, run);

    const rawBody: string[] = [];
    for (let j = block.bodyMarker + 1; j < block.end;) {
      const run = runAt.get(j);
      if (run) {
        const rendered = formatted.get(run.start);
        if (rendered) rawBody.push(...rendered);
        else rawBody.push(...lines.slice(run.start, run.end + 1));
        j = run.end + 1;
      } else {
        rawBody.push(trimEnd(lines[j]));
        j += 1;
      }
    }

    const normalized = normalizeBodySection(rawBody);
    if (normalized.lines.length > 0) {
      out.push("");
      const bodyOffset = out.length;
      out.push(...normalized.lines);
      refGroups = normalized.refGroups.map((group) => ({
        start: bodyOffset + group.start,
        length: group.length,
      }));
    }
  }

  if (!lastInFile) {
    const trailing = countTrailingBlanks(lines, block.start, block.end);
    if (!blockHasContent(block, lines)) {
      // Consecutive `###` blocks: preserve existing blanks, add none.
      out.push(...Array<string>(trailing).fill(""));
    } else {
      // At least one blank line between requests; keep user extras.
      out.push(...Array<string>(Math.max(1, trailing)).fill(""));
    }
  }

  return { lines: out, refGroups };
}

function overlapsSelection(block: RawBlock, startLine: number, endLine: number): boolean {
  const blockStart = block.start + 1;
  const blockEnd = block.end;
  return startLine <= blockEnd && endLine >= blockStart;
}

/**
 * Format an `.http` document.
 *
 * `selection === null` → whole file. A selection fully inside one body
 * run formats only that run; otherwise the selection expands to the
 * touched request blocks (smallest complete unit).
 */
export async function formatHttpDocument(
  content: string,
  eol: string,
  selection: HttpSelection | null,
  formatRun: HttpRunFormatter,
): Promise<HttpFormatResult> {
  const none = (message: string): HttpFormatResult => ({
    mode: "none",
    content: null,
    edits: [],
    foldLines: [],
    skipped: [],
    errors: [],
    message,
  });

  const bom = content.startsWith(BOM) ? BOM : "";
  const { lines, finalNewline } = splitLines(bom === "" ? content : content.slice(1));
  if (lines.length === 0) return none(i18n.t("editor.formatter.emptyFile"));

  const blocks = parseBlocks(lines);
  if (!blocks.some((block) => block.requestLine !== null)) {
    return none(i18n.t("editor.formatter.noRequestBlocks"));
  }

  const errorsFor = (targets: RawBlock[]): HttpSkip[] =>
    targets
      .filter((block) => block.error !== null)
      .map((block) => ({ line: block.start + 1, reason: block.error as string }));

  // ---- Selection → mode -------------------------------------------------
  let mode: "whole" | "blocks" | "body" = "whole";
  let bodyTarget: RawRun | null = null;
  let hits: RawBlock[] = [];
  if (selection !== null) {
    const startLine = Math.max(1, Math.min(selection.startLine, lines.length));
    const endLine = Math.max(startLine, Math.min(selection.endLine, lines.length));
    hits = blocks.filter(
      (block) => block.requestLine !== null && overlapsSelection(block, startLine, endLine),
    );
    if (hits.length === 0) return none(i18n.t("editor.formatter.selectionNoRequest"));

    if (hits.length === 1) {
      const candidates = hits[0].runs.filter(
        (run) => startLine >= run.start + 1 && endLine <= run.end + 1,
      );
      if (candidates.length > 0) {
        mode = "body";
        bodyTarget = candidates[0];
      } else {
        mode = "blocks";
      }
    } else {
      mode = "blocks";
    }
  }

  // ---- Body-only mode ---------------------------------------------------
  if (mode === "body" && bodyTarget !== null) {
    const block = hits[0];
    const blocked = errorsFor([block]);
    if (blocked.length > 0) return none(blocked[0].reason);
    if (bodyTarget.skip !== null) return none(bodyTarget.skip);
    if (bodyTarget.kind === "unknown") {
      return none(i18n.t("editor.formatter.unsupportedBodyType"));
    }
    const rawText = bodyTarget.rawLines.join("\n");
    const result = await formatRun(rawText, bodyTarget.kind, eol);
    if (!result.ok) return none(result.reason);
    const formattedLines = splitFormattedText(result.text);
    if (formattedLines.join(eol) === bodyTarget.rawLines.join(eol)) {
      return {
        mode: "body",
        content: null,
        edits: [],
        foldLines: [],
        skipped: [],
        errors: [],
        message: null,
      };
    }
    return {
      mode: "body",
      content: null,
      edits: [
        {
          startLine: bodyTarget.start + 1,
          endLine: bodyTarget.end + 1,
          text: formattedLines.join(eol),
        },
      ],
      foldLines: [],
      skipped: [],
      errors: [],
      message: null,
    };
  }

  // ---- Whole / blocks ---------------------------------------------------
  const firstIndex = mode === "whole" ? 0 : blocks.indexOf(hits[0]);
  const lastIndex = mode === "whole" ? blocks.length - 1 : blocks.indexOf(hits[hits.length - 1]);
  const scoped = blocks.slice(firstIndex, lastIndex + 1);
  const firstStart = scoped[0].start;
  const lastEnd = scoped[scoped.length - 1].end;

  const skipped: HttpSkip[] = [];
  const formatted = new Map<number, string[]>();
  for (const block of scoped) {
    if (block.error !== null) continue;
    if (block.hasScripts) {
      skipped.push({
        line: block.start + 1,
        reason: i18n.t("editor.formatter.scriptsUnsupported"),
      });
      continue;
    }
    for (const run of block.runs) {
      if (run.skip !== null) {
        skipped.push({ line: run.start + 1, reason: run.skip });
        continue;
      }
      if (run.kind === "unknown") {
        skipped.push({
          line: run.start + 1,
          reason: i18n.t("editor.formatter.unsupportedBodyType"),
        });
        continue;
      }
      const result = await formatRun(run.rawLines.join("\n"), run.kind, eol);
      if (!result.ok) {
        skipped.push({ line: run.start + 1, reason: result.reason });
        continue;
      }
      formatted.set(run.start, splitFormattedText(result.text));
    }
  }

  const out: string[] = [];
  const refGroups: RefGroup[] = [];
  for (const block of scoped) {
    const rendered = renderBlock(block, lines, formatted, block.end >= lines.length);
    const offset = out.length;
    out.push(...rendered.lines);
    for (const group of rendered.refGroups) {
      if (group.length >= 2) {
        refGroups.push({ start: offset + group.start, length: group.length });
      }
    }
  }

  let leadingTrim = 0;
  if (firstStart === 0) {
    while (leadingTrim < out.length && out[leadingTrim] === "") leadingTrim += 1;
    if (leadingTrim > 0) out.splice(0, leadingTrim);
  }
  if (lastEnd >= lines.length) {
    while (out.length > 0 && out[out.length - 1] === "") out.pop();
  }

  const prefix = mode === "whole" ? 0 : firstStart;
  const nextLines =
    mode === "whole" ? out : [...lines.slice(0, firstStart), ...out, ...lines.slice(lastEnd)];
  const trailingNewline = mode === "whole" ? nextLines.length > 0 : finalNewline;
  const nextContent =
    nextLines.length > 0 ? `${bom}${nextLines.join(eol)}${trailingNewline ? eol : ""}` : bom;

  const foldLines = refGroups
    .map((group) => prefix + group.start - leadingTrim + 1)
    .filter((line) => line > 0);

  return {
    mode,
    content: nextContent === content ? null : nextContent,
    edits: [],
    foldLines,
    skipped,
    errors: errorsFor(scoped),
    message: null,
  };
}
