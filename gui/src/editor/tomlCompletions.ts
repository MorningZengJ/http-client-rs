import { HTTP_METHODS, KNOWN_HEADERS } from "./headersSchema";

/**
 * Why TOML needs a custom completion provider:
 * Monaco ships no TOML language service and no maintained `monaco-toml`
 * package exists. The header-rule schema is tiny, so a line-context
 * scanner is more maintainable than pulling in a TOML parser/LSP.
 */

export type TomlTable = "root" | "rule" | "ruleHeaders" | "headers" | "other";
export type TomlSuggestionKind = "property" | "keyword" | "table";

export interface TomlSuggestion {
  label: string;
  insertText: string;
  detail: string;
  kind: TomlSuggestionKind;
  /** 0-based columns on the current line; the provider converts to Monaco's 1-based range. */
  replaceStart: number;
  replaceEnd: number;
}

export interface TomlCompletionContext {
  table: TomlTable;
  /** Text of the current line before the cursor. */
  before: string;
  /** True when the line already has `key =`; then value completions apply. */
  afterEquals: boolean;
  /** Lowercased key of a `key = value` line, or null. */
  valueKey: string | null;
  /** True when the value is an unclosed array (`method = [`). */
  inArray: boolean;
  /** Unclosed quote around the cursor, if any. */
  quote: '"' | "'" | null;
  /** True when the user is typing a `[table]` header. */
  openTable: boolean;
}

const TABLE_SUGGESTIONS: Array<{ label: string; name: string }> = [
  { label: "[headers]", name: "headers" },
  { label: "[[rules]]", name: "rules" },
  { label: "[rules.headers]", name: "rules.headers" },
];

const RULE_KEY_SUGGESTIONS: Array<{ label: string; detail: string }> = [
  { label: "method", detail: "HTTP methods this rule applies to" },
  { label: "url", detail: "Regex matched against the final URL" },
  { label: "override", detail: "Replace same-named request headers" },
];

function stripLineEnding(line: string): string {
  return line.endsWith("\r") ? line.slice(0, -1) : line;
}

/** Scan the table headers above `lineIndex`; returns the table the cursor is in. */
function tableAt(lines: string[], lineIndex: number): TomlTable {
  let table: TomlTable = "root";
  let inTriple: '"""' | "'''" | null = null;
  for (let i = 0; i < lineIndex; i += 1) {
    const line = lines[i];
    if (inTriple) {
      if (line.includes(inTriple)) inTriple = null;
      continue;
    }
    const doubles = (line.match(/"""/g) ?? []).length;
    const singles = (line.match(/'''/g) ?? []).length;
    if (doubles % 2 === 1) {
      inTriple = '"""';
      continue;
    }
    if (singles % 2 === 1) {
      inTriple = "'''";
      continue;
    }

    const arrayTable = /^\s*\[\[\s*([^\]]+?)\s*\]\]\s*(?:#.*)?$/.exec(line);
    if (arrayTable) {
      table = arrayTable[1].trim().toLowerCase() === "rules" ? "rule" : "other";
      continue;
    }
    const simpleTable = /^\s*\[\s*([^\]]+?)\s*\]\s*(?:#.*)?$/.exec(line);
    if (simpleTable) {
      const name = simpleTable[1].trim().toLowerCase();
      if (name === "headers") table = "headers";
      else if (name === "rules.headers") table = "ruleHeaders";
      else table = "other";
    }
  }
  return table;
}

function unclosedQuote(value: string): '"' | "'" | null {
  let quote: '"' | "'" | null = null;
  for (const char of value) {
    if (quote) {
      if (char === quote) quote = null;
    } else if (char === '"' || char === "'") {
      quote = char;
    }
  }
  return quote;
}

/** Context of the cursor inside a `.headers.toml` buffer. */
export function tomlCompletionContext(
  text: string,
  lineIndex: number,
  column: number,
): TomlCompletionContext {
  const lines = text.split("\n").map(stripLineEnding);
  const before = (lines[lineIndex] ?? "").slice(0, Math.max(0, column));
  const table = tableAt(lines, lineIndex);

  const assignment = /^\s*(?:"([^"]*)"|'([^']*)'|([A-Za-z0-9_-]+))\s*=\s*(.*)$/.exec(before);
  const valueKey = assignment
    ? (assignment[1] ?? assignment[2] ?? assignment[3] ?? "").toLowerCase()
    : null;
  const valueText = assignment ? assignment[4] : "";
  const openBrackets = (valueText.match(/\[/g) ?? []).length;
  const closeBrackets = (valueText.match(/\]/g) ?? []).length;

  return {
    table,
    before,
    afterEquals: assignment !== null,
    valueKey,
    inArray: openBrackets > closeBrackets,
    quote: assignment ? unclosedQuote(valueText) : null,
    openTable: /^\s*\[{1,2}[^\]]*$/.test(before),
  };
}

function matchesPrefix(label: string, prefix: string): boolean {
  return prefix.length === 0 || label.toLowerCase().startsWith(prefix.toLowerCase());
}

function tableItems(before: string, column: number, replaceStart?: number): TomlSuggestion[] {
  const typed = before.trim().replace(/^\[+/, "");
  const start = replaceStart ?? Math.max(before.search(/\[/), 0);
  return TABLE_SUGGESTIONS.filter((item) => matchesPrefix(item.name, typed)).map((item) => ({
    label: item.label,
    insertText: item.label,
    detail: "Header-rule table",
    kind: "table",
    replaceStart: start,
    replaceEnd: column,
  }));
}

/** Value region after `key =`, skipping spaces and an opening array bracket/quote. */
function valueRange(
  before: string,
  column: number,
  quoted: boolean,
): { start: number; end: number } {
  const equals = before.indexOf("=");
  let start = equals + 1;
  while (start < before.length && (before[start] === " " || before[start] === "\t")) start += 1;
  if (before[start] === "[") start += 1;
  while (start < before.length && (before[start] === " " || before[start] === "\t")) start += 1;
  if (quoted && (before[start] === '"' || before[start] === "'")) start += 1;
  return { start, end: column };
}

function valueSuggestions(context: TomlCompletionContext, column: number): TomlSuggestion[] {
  const key = context.valueKey;
  // Header values are free text; only rule-level values have hints.
  if (key !== "method" && key !== "override") return [];
  if (key === "override") {
    return ["true", "false"]
      .filter((value) =>
        matchesPrefix(value, context.before.slice(context.before.indexOf("=") + 1).trim()),
      )
      .map((value) => ({
        label: value,
        insertText: value,
        detail: "Boolean",
        kind: "keyword",
        replaceStart: valueRange(context.before, column, false).start,
        replaceEnd: column,
      }));
  }

  const prefix = context.before
    .slice(context.before.indexOf("=") + 1)
    .replace(/[\[\s"']/g, "")
    .trim();
  const started = valueRange(context.before, column, context.quote !== null).start;
  return HTTP_METHODS.filter((method) => matchesPrefix(method, prefix)).map((method) => ({
    label: method,
    insertText: context.quote ? method : `"${method}"`,
    detail: "HTTP method",
    kind: "keyword",
    replaceStart: started,
    replaceEnd: column,
  }));
}

/** Completion items for the cursor in a `.headers.toml` buffer. */
export function tomlCompletionsAt(
  text: string,
  lineIndex: number,
  column: number,
): TomlSuggestion[] {
  const context = tomlCompletionContext(text, lineIndex, column);

  if (context.openTable) return tableItems(context.before, column);
  if (context.afterEquals) return valueSuggestions(context, column);

  const token = /[A-Za-z0-9_-]*$/.exec(context.before)?.[0] ?? "";
  const start = column - token.length;

  if (context.table === "root" || context.table === "other") {
    return tableItems(context.before, column, start);
  }

  if (context.table === "rule") {
    const keys: TomlSuggestion[] = RULE_KEY_SUGGESTIONS.filter((item) =>
      matchesPrefix(item.label, token),
    ).map((item) => ({
      label: item.label,
      insertText: item.label,
      detail: item.detail,
      kind: "property",
      replaceStart: start,
      replaceEnd: column,
    }));
    // `headers` is the sub-table of the current rule.
    if (matchesPrefix("rules.headers", `rules.${token}`) || matchesPrefix("headers", token)) {
      keys.push({
        label: "[rules.headers]",
        insertText: "[rules.headers]",
        detail: "Headers for this rule",
        kind: "table",
        replaceStart: start,
        replaceEnd: column,
      });
    }
    return keys;
  }

  return KNOWN_HEADERS.filter((name) => matchesPrefix(name, token)).map((name) => ({
    label: name,
    insertText: name,
    detail: "Common HTTP header",
    kind: "property" as const,
    replaceStart: start,
    replaceEnd: column,
  }));
}
