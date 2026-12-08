import type { RunResult } from "./types";

/** One `<> <filename>` reference to place under a request block. */
export interface ResponseRef {
  /** 1-based request line (`RunResult.request.line`). */
  line: number;
  /** Basename of the auto-saved response file. */
  filename: string;
}

/**
 * Cheap identity of the `<>` lines in `content`: identical signatures
 * mean no reference was added, removed, or reordered. The store uses
 * it to refresh the output-directory index only when references
 * actually change, not on every keystroke.
 */
export function responseRefSignature(content: string): string {
  // Ordinary edits in files without response references are the common
  // case; avoid splitting the buffer unless `<>` exists at all.
  if (!content.includes("<>")) return "";
  const refs: string[] = [];
  for (const line of content.split(/\r?\n/)) {
    if (/^\s*<>\s+\S/.test(line)) refs.push(line.trim());
  }
  return refs.join("\u0000");
}

/** Auto-saved bodies of one run batch, deduped by (line, filename). */
export function collectResponseRefs(results: RunResult[]): ResponseRef[] {
  const seen = new Set<string>();
  const out: ResponseRef[] = [];
  for (const result of results) {
    const file = result.auto_saved;
    if (!file) continue;
    const filename = file.path.split(/[\\/]/).pop();
    if (!filename) continue;
    const key = `${result.request.line}\0${filename}`;
    if (seen.has(key)) continue;
    seen.add(key);
    out.push({ line: result.request.line, filename });
  }
  return out;
}

export interface InsertResult {
  /** Buffer text with the `<>` lines spliced in. */
  content: string;
  /**
   * 1-based first-line numbers of every group an insertion landed in
   * (the newest `<>` line — groups are newest-first). Callers use these
   * to fold the groups programmatically after the editor applies the
   * new content. Deduped/skipped refs produce no entry.
   */
  foldLines: number[];
}

/**
 * Insert `<> <filename>` lines into the blocks owning `refs`. Newest
 * reference goes above older ones; a block that already references the
 * same filename is left untouched (same-second re-runs). Returns the
 * content unchanged (and no fold lines) when there is nothing to do.
 */
export function insertResponseRefs(content: string, refs: ResponseRef[]): InsertResult {
  if (refs.length === 0) return { content, foldLines: [] };
  const eol = content.includes("\r\n") ? "\r\n" : "\n";
  const lines = content.split(/\r?\n/);
  const foldLines: number[] = [];
  // High line numbers first: an insertion never shifts the block start
  // of the requests still to process.
  const sorted = [...refs].sort((a, b) => b.line - a.line);

  for (const { line, filename } of sorted) {
    const start = line - 1; // parser/Monaco lines are 1-based
    if (start < 0 || start >= lines.length) continue;
    if (lines[start].startsWith("###")) continue; // stale line number
    let end = start + 1;
    while (end < lines.length && !lines[end].startsWith("###")) end += 1;

    const refLine = `<> ${filename}`;
    let duplicate = false;
    let insertAt: number | null = null;
    for (let j = start; j < end; j += 1) {
      const trimmed = lines[j].trim();
      if (!trimmed.startsWith("<>")) continue;
      if (trimmed.slice(2).trim() === filename) duplicate = true;
      if (insertAt === null) insertAt = j; // newest above older refs
    }
    if (duplicate) continue;
    if (insertAt === null) {
      insertAt = end;
      // At EOF keep the file's trailing newline in last position.
      if (insertAt === lines.length && insertAt > start && lines[insertAt - 1].trim() === "") {
        insertAt -= 1;
      }
    }
    lines.splice(insertAt, 0, refLine);
    foldLines.push(insertAt + 1); // 1-based line of the new group head
  }
  return { content: lines.join(eol), foldLines };
}
