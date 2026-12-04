import { isMap, isScalar, isSeq, parseDocument } from "yaml";
import type { YAMLMap } from "yaml";
import { isKnownHeader } from "./headersSchema";

/**
 * Semantic ranges for header names in `.headers.*` files.
 *
 * The Monaco theme paints these ranges over the format's syntactic
 * tokens, so a known header (Authorization, Content-Type, …) and a
 * custom header (X-Client) can use different colors without changing
 * the YAML/JSON/TOML grammar.
 */

export interface HeaderRange {
  /** Absolute UTF-16 offset in the document (Monaco columns are UTF-16). */
  start: number;
  end: number;
  /** True for a common header name; false for a custom one. */
  known: boolean;
}

/** Remove the surrounding quotes from a quoted mapping key. */
function trimKeyQuotes(text: string, start: number, end: number): { start: number; end: number } {
  if (end - start < 2) return { start, end };
  const first = text[start];
  const last = text[end - 1];
  if ((first === '"' && last === '"') || (first === "'" && last === "'")) {
    return { start: start + 1, end: end - 1 };
  }
  return { start, end };
}

function pairValue(map: YAMLMap, name: string): unknown {
  for (const pair of map.items) {
    if (isScalar(pair.key) && String(pair.key.value) === name) return pair.value;
  }
  return undefined;
}

function collectHeaderKeys(map: YAMLMap, text: string, out: HeaderRange[]): void {
  for (const pair of map.items) {
    if (!isScalar(pair.key)) continue;
    const name = pair.key.value;
    if (typeof name !== "string" || !pair.key.range) continue;
    const range = trimKeyQuotes(text, pair.key.range[0], pair.key.range[1]);
    if (range.end > range.start) {
      out.push({ ...range, known: isKnownHeader(name) });
    }
  }
}

/**
 * Header-name key ranges in YAML and JSON.
 *
 * JSON is a YAML subset, so the same AST walk covers `.headers.json`
 * without a second parser. The document is parsed best-effort: while
 * the user is typing, `yaml` still yields a partial tree, and a hard
 * parse failure simply yields no ranges.
 */
export function headerKeyRangesFromYamlOrJson(text: string): HeaderRange[] {
  let document;
  try {
    document = parseDocument(text, { uniqueKeys: false });
  } catch {
    return [];
  }

  const out: HeaderRange[] = [];
  const root = document.contents;
  if (!isMap(root)) return out;

  const top = pairValue(root, "headers");
  if (isMap(top)) collectHeaderKeys(top, text, out);

  const rules = pairValue(root, "rules");
  if (isSeq(rules)) {
    for (const rule of rules.items) {
      if (!isMap(rule)) continue;
      const headers = pairValue(rule, "headers");
      if (isMap(headers)) collectHeaderKeys(headers, text, out);
    }
  }

  return out.sort((a, b) => a.start - b.start);
}

type TomlTable = "root" | "rule" | "ruleHeaders" | "headers" | "other";

function tableOf(name: string): TomlTable {
  const lower = name.trim().toLowerCase();
  if (lower === "rules") return "rule";
  if (lower === "rules.headers") return "ruleHeaders";
  if (lower === "headers") return "headers";
  return "other";
}

/**
 * Header-name key ranges in TOML. A line scanner is enough: header
 * names only appear as keys inside `[headers]` or `[rules.headers]`.
 * Inline tables and dotted keys are not covered (the template does not
 * use them); multiline strings are skipped so their contents cannot
 * produce false positives.
 */
export function headerKeyRangesFromToml(text: string): HeaderRange[] {
  const out: HeaderRange[] = [];
  let table: TomlTable = "root";
  let inTriple: '"""' | "'''" | null = null;
  let lineStart = 0;

  for (const rawLine of text.split("\n")) {
    const line = rawLine.endsWith("\r") ? rawLine.slice(0, -1) : rawLine;
    const offset = lineStart;
    lineStart += rawLine.length + 1;

    if (inTriple) {
      if (line.includes(inTriple)) inTriple = null;
      continue;
    }

    const arrayTable = /^\s*\[\[\s*([^\]]+?)\s*\]\]\s*(?:#.*)?$/.exec(line);
    if (arrayTable) {
      table = tableOf(arrayTable[1]);
      continue;
    }
    const simpleTable = /^\s*\[\s*([^\]]+?)\s*\]\s*(?:#.*)?$/.exec(line);
    if (simpleTable) {
      table = tableOf(simpleTable[1]);
      continue;
    }

    if (table === "headers" || table === "ruleHeaders") {
      const key = /^(\s*)(?:"([^"]*)"|'([^']*)'|([A-Za-z0-9_-]+))(\s*=)/.exec(line);
      if (key) {
        const leading = key[1].length;
        let name: string;
        let keyStart: number;
        if (key[2] !== undefined) {
          name = key[2];
          keyStart = offset + leading + 1;
        } else if (key[3] !== undefined) {
          name = key[3];
          keyStart = offset + leading + 1;
        } else {
          name = key[4];
          keyStart = offset + leading;
        }
        const keyEnd = keyStart + name.length;
        if (keyEnd > keyStart) {
          out.push({ start: keyStart, end: keyEnd, known: isKnownHeader(name) });
        }
      }
    }

    const doubles = (line.match(/"""/g) ?? []).length;
    const singles = (line.match(/'''/g) ?? []).length;
    if (doubles % 2 === 1) inTriple = '"""';
    else if (singles % 2 === 1) inTriple = "'''";
  }

  return out;
}

function lineIndexAt(lineStarts: number[], offset: number): number {
  let low = 0;
  let high = lineStarts.length - 1;
  while (low < high) {
    const mid = Math.ceil((low + high) / 2);
    if (lineStarts[mid] <= offset) low = mid;
    else high = mid - 1;
  }
  return low;
}

/**
 * Encode semantic ranges in Monaco's LSP-style delta format:
 * `[deltaLine, deltaStartChar, length, tokenTypeIndex, tokenModifiers]`.
 * Type 0 = known header, type 1 = custom header.
 */
export function encodeSemanticTokens(text: string, ranges: HeaderRange[]): Uint32Array {
  const lineStarts = [0];
  for (let i = 0; i < text.length; i += 1) {
    if (text.charCodeAt(i) === 10) lineStarts.push(i + 1);
  }

  const sorted = ranges
    .filter((range) => range.end > range.start)
    .sort((a, b) => a.start - b.start || a.end - b.end);

  const data: number[] = [];
  let previousLine = 0;
  let previousStart = 0;
  let lastEnd = -1;

  for (const range of sorted) {
    if (range.start < lastEnd) continue;
    const line = lineIndexAt(lineStarts, range.start);
    const lineStart = lineStarts[line];
    const lineEnd = line + 1 < lineStarts.length ? lineStarts[line + 1] - 1 : text.length;
    const end = Math.min(range.end, lineEnd);
    if (end <= range.start) continue;

    const character = range.start - lineStart;
    const deltaLine = line - previousLine;
    const deltaStart = deltaLine === 0 ? character - previousStart : character;
    data.push(deltaLine, deltaStart, end - range.start, range.known ? 0 : 1, 0);

    previousLine = line;
    previousStart = character;
    lastEnd = range.end;
  }

  return new Uint32Array(data);
}
