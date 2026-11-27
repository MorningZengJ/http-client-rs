/**
 * Three-way text merge helpers.
 *
 * `node-diff3` is the line-based diff3 implementation (the same family as
 * GNU diff3). It must be fed **line arrays**, not strings: its string
 * mode splits on whitespace by default, which would destroy line
 * structure. `splitLines` keeps each line's terminator so joining is a
 * byte-for-byte round-trip (LF / CRLF / mixed / no final newline).
 *
 * The merge panel represents unresolved conflicts with explicit marker
 * blocks in the result buffer (`<<<<<<< MINE #n` / `======= #n` /
 * `>>>>>>> DISK #n`). Scanning the current result text — rather than
 * cached line offsets — keeps the panel correct after the user edits
 * the result manually.
 */

import { diff3Merge } from "node-diff3";

export interface MergeConflict {
  /** Lines from "mine" (the editor buffer). */
  a: string[];
  /** 0-based line index of `a` in the ours buffer. */
  aIndex: number;
  /** Lines from the common base. */
  o: string[];
  oIndex: number;
  /** Lines from the new disk content. */
  b: string[];
  /** 0-based line index of `b` in the disk buffer. */
  bIndex: number;
}

export interface MergeRegion {
  /** Clean-merge lines; present when this region merged automatically. */
  ok?: string[];
  /** Conflict content; present when manual resolution is needed. */
  conflict?: MergeConflict;
}

export interface MergeAnalysis {
  ours: string;
  base: string;
  theirs: string;
  regions: MergeRegion[];
  /** True when no conflict region remains after diff3. */
  clean: boolean;
  /** Merged text when `clean`; `null` when manual resolution is needed. */
  merged: string | null;
  conflicts: MergeConflict[];
}

/** Upper bounds above which the merge UI is not offered. */
export const MAX_MERGE_CHARS = 2 * 1024 * 1024;
export const MAX_MERGE_LINES = 50_000;

/**
 * Split text into lines **including their terminators**. Empty input is
 * the empty array; joining with `""` reconstructs the input exactly.
 */
export function splitLines(text: string): string[] {
  if (text === "") return [];
  return text.match(/[^\r\n]*(?:\r\n|\r|\n)|[^\r\n]+$/g) ?? [];
}

export function joinLines(lines: readonly string[]): string {
  return lines.join("");
}

/** Dominant line ending; ties and files without newlines default to LF. */
export function detectEol(text: string): "\n" | "\r\n" {
  let crlf = 0;
  let lf = 0;
  for (let i = 0; i < text.length; i++) {
    if (text[i] !== "\n") continue;
    if (i > 0 && text[i - 1] === "\r") crlf++;
    else lf++;
  }
  return crlf > lf ? "\r\n" : "\n";
}

/** Run diff3 on line arrays. */
export function analyzeMerge(
  base: string,
  ours: string,
  theirs: string,
): MergeAnalysis {
  const raw = diff3Merge<string>(
    splitLines(ours),
    splitLines(base),
    splitLines(theirs),
    { excludeFalseConflicts: true },
  );
  const regions: MergeRegion[] = raw.map((region) =>
    region.conflict !== undefined
      ? { conflict: region.conflict }
      : { ok: region.ok ?? [] },
  );
  const conflicts = regions.flatMap((region) =>
    region.conflict ? [region.conflict] : [],
  );
  const clean = conflicts.length === 0;
  const merged = clean
    ? joinLines(regions.flatMap((region) => region.ok ?? []))
    : null;
  return { ours, base, theirs, regions, clean, merged, conflicts };
}

/** Refuse to open the merge UI for very large inputs. */
export function mergeTooLarge(
  ...texts: string[]
): boolean {
  return texts.some(
    (text) =>
      text.length > MAX_MERGE_CHARS ||
      splitLines(text).length > MAX_MERGE_LINES,
  );
}

export interface ConflictBlock {
  /** Marker number (`#n`); unique within one result buffer. */
  id: number;
  /** 0-based index of the `<<<<<<< MINE #n` line. */
  startLine: number;
  /** 0-based index of the `======= #n` line. */
  separatorLine: number;
  /** 0-based index of the `>>>>>>> DISK #n` line. */
  endLine: number;
  /** Lines between the start marker and the separator (with EOLs). */
  mine: string[];
  /** Lines between the separator and the end marker (with EOLs). */
  theirs: string[];
}

const MINE_MARKER = "<<<<<<< MINE #";
const SEPARATOR_MARKER = "======= #";
const DISK_MARKER = ">>>>>>> DISK #";

function lineText(line: string): string {
  return line.replace(/\r\n$/, "").replace(/\n$/, "").replace(/\r$/, "");
}

function markerId(line: string, prefix: string): number | null {
  const text = lineText(line);
  if (!text.startsWith(prefix)) return null;
  const rest = text.slice(prefix.length).trim();
  if (!/^\d+$/.test(rest)) return null;
  const id = Number(rest);
  return id > 0 ? id : null;
}

/**
 * Build the initial result text: clean regions concatenated, conflicts
 * wrapped in marker blocks. Marker lines use the file's dominant EOL.
 */
export function buildConflictResult(
  analysis: MergeAnalysis,
  eol: "\n" | "\r\n" = detectEol(analysis.ours || analysis.theirs),
): string {
  const out: string[] = [];
  const terminated = (lines: readonly string[]): string[] => {
    if (lines.length === 0) return [];
    const copy = [...lines];
    const last = copy[copy.length - 1]!;
    if (!/[\r\n]$/.test(last)) copy[copy.length - 1] = last + eol;
    return copy;
  };
  let id = 0;
  for (const region of analysis.regions) {
    if (region.conflict !== undefined) {
      id++;
      out.push(`${MINE_MARKER}${id}${eol}`);
      out.push(...terminated(region.conflict.a));
      out.push(`${SEPARATOR_MARKER}${id}${eol}`);
      out.push(...terminated(region.conflict.b));
      out.push(`${DISK_MARKER}${id}${eol}`);
      continue;
    }
    out.push(...(region.ok ?? []));
  }
  return joinLines(out);
}

/**
 * Find all complete marker blocks in the **current** result text. A
 * marker edited or deleted by the user simply stops matching — that
 * block is then treated as resolved (the user's choice).
 */
export function scanConflictBlocks(text: string): ConflictBlock[] {
  const lines = splitLines(text);
  const blocks: ConflictBlock[] = [];
  let i = 0;
  while (i < lines.length) {
    const id = markerId(lines[i]!, MINE_MARKER);
    if (id === null) {
      i++;
      continue;
    }
    let separator = -1;
    let end = -1;
    for (let j = i + 1; j < lines.length; j++) {
      const text = lineText(lines[j]!);
      // A new start marker before this block completes means the current
      // one is malformed; let the outer loop pick the nested one up.
      if (markerId(lines[j]!, MINE_MARKER) !== null) break;
      if (separator < 0) {
        if (text === `${SEPARATOR_MARKER}${id}`) separator = j;
      } else if (text === `${DISK_MARKER}${id}`) {
        end = j;
        break;
      }
    }
    if (separator >= 0 && end > separator) {
      blocks.push({
        id,
        startLine: i,
        separatorLine: separator,
        endLine: end,
        mine: lines.slice(i + 1, separator),
        theirs: lines.slice(separator + 1, end),
      });
      i = end + 1;
    } else {
      i++;
    }
  }
  return blocks;
}

/** Replace one unresolved conflict block with either side. */
export function resolveConflictBlock(
  text: string,
  id: number,
  side: "mine" | "disk",
): string {
  const block = scanConflictBlocks(text).find((entry) => entry.id === id);
  if (!block) return text;
  const lines = splitLines(text);
  const replacement = side === "mine" ? block.mine : block.theirs;
  return joinLines([
    ...lines.slice(0, block.startLine),
    ...replacement,
    ...lines.slice(block.endLine + 1),
  ]);
}

/** Resolve every remaining conflict block with one side. */
export function resolveAllConflicts(
  text: string,
  side: "mine" | "disk",
): string {
  let result = text;
  for (const block of scanConflictBlocks(text)) {
    result = resolveConflictBlock(result, block.id, side);
  }
  return result;
}

export function countUnresolved(text: string): number {
  return scanConflictBlocks(text).length;
}

/**
 * True when the text contains marker-like lines that do not form a
 * complete block. Applying such a result would write conflict markers
 * into the file, so the panel blocks it.
 */
export function hasMarkerNoise(text: string): boolean {
  const lines = splitLines(text);
  const markerLines = lines.filter(
    (line) =>
      markerId(line, MINE_MARKER) !== null ||
      markerId(line, SEPARATOR_MARKER) !== null ||
      markerId(line, DISK_MARKER) !== null,
  ).length;
  return markerLines !== scanConflictBlocks(text).length * 3;
}
