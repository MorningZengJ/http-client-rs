/**
 * Classify the token under the cursor (or in a line) for Ctrl+click
 * navigation. One implementation serves both the hover decorations and
 * the click handler so they can never disagree.
 *
 * Columns are 0-based UTF-16 units — exactly what Monaco reports.
 */

/** A jumpable token found in a line. */
export type JumpToken =
  | { kind: "variable"; name: string; start: number; end: number }
  | { kind: "fileRef"; ref: string; start: number; end: number };

/** The `{{name}}` variant of [`JumpToken`]. */
export type VariableToken = Extract<JumpToken, { kind: "variable" }>;

/** `{{name}}` placeholders in `line`, skipping dynamic `$…` names.
 *  Language-agnostic: header-rule files use this directly so their
 *  YAML/TOML/JSON lines are never mistaken for `.http` file refs. */
export function variableTokensInLine(line: string): VariableToken[] {
  // Most `.http` lines have no placeholder; skip the regex entirely.
  if (!line.includes("{{")) return [];
  const out: VariableToken[] = [];
  const re = /\{\{([^{}]*)\}\}/g;
  let match: RegExpExecArray | null;
  while ((match = re.exec(line)) !== null) {
    const name = match[1].trim();
    if (!name || name.startsWith("$")) continue;
    out.push({
      kind: "variable",
      name,
      start: match.index,
      end: match.index + match[0].length,
    });
  }
  return out;
}

/** File-reference spans on `line` (`>> path`, `<> path`, `< path`). */
function fileRefTokens(line: string): JumpToken[] {
  // File references start with `<`/`>`, or with `=` for the file-level
  // common script (`= path.js`). Ordinary lines skip both regexes.
  const trimmed = line.trimStart();
  if (!line.includes("<") && !line.includes(">") && !trimmed.startsWith("=")) return [];
  const out: JumpToken[] = [];
  // Save directives `>> path` / `>>! path`, response reference `<> path`.
  const save = line.match(/^\s*(?:>>!?|<>)\s+(\S.*)$/);
  if (save) {
    const start = line.indexOf(save[1]);
    out.push({
      kind: "fileRef",
      ref: save[1].trim(),
      start,
      end: start + save[1].length,
    });
    return out;
  }
  // File-level common block: `= path.js` (not `={%...%}`).
  const common = line.match(/^\s*=\s+(\S.*\.(?:js|mjs|cjs))\s*$/i);
  if (common) {
    const start = line.indexOf(common[1]);
    out.push({
      kind: "fileRef",
      ref: common[1].trim(),
      start,
      end: start + common[1].length,
    });
    return out;
  }
  // Body file reference: `< path` (whitespace required after `<` so
  // XML-ish `<root>` is never treated as a link). `< {%` is a handler
  // script, not a file reference.
  const body = line.match(/^\s*<\s+(\S.*)$/);
  if (body && !body[1].trimStart().startsWith("{%")) {
    const start = line.indexOf(body[1]);
    out.push({
      kind: "fileRef",
      ref: body[1].trim(),
      start,
      end: start + body[1].length,
    });
  }
  return out;
}

/** Every jumpable token in `line` (for hover decorations). */
export function tokensInLine(line: string): JumpToken[] {
  // One cheap scan decides whether either tokenizer can match at all.
  const trimmed = line.trimStart();
  if (
    !line.includes("{{") &&
    !line.includes("<") &&
    !line.includes(">") &&
    !trimmed.startsWith("=")
  ) {
    return [];
  }
  const refs = fileRefTokens(line);
  // A file-ref line owns the whole path — including embedded `{{…}}`:
  // clicking `>> {{history}}/x.json` should open the file, not the var.
  if (refs.length > 0) return refs;
  return variableTokensInLine(line);
}

/** The `{{…}}` token under 0-based `column`, or `null`. */
export function variableTokenAt(line: string, column: number): VariableToken | null {
  return (
    variableTokensInLine(line).find((token) => column >= token.start && column < token.end) ?? null
  );
}

/** `<> path` — a response reference (auto-saved body), as opposed to a
 *  `>>` save target or a `<` body reference. Mirrors `fileRefTokens`. */
export function isResponseReferenceLine(line: string): boolean {
  return /^\s*<>\s+\S/.test(line);
}

/** The token under 0-based `column`, or `null`. */
export function tokenAt(line: string, column: number): JumpToken | null {
  return tokensInLine(line).find((token) => column >= token.start && column < token.end) ?? null;
}
