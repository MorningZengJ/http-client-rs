/**
 * Folding logic for `.http` buffers — pure text, no Monaco imports so
 * it stays unit-testable in the plain Node test environment (importing
 * `monaco-editor` pulls in browser globals). The language module maps
 * these ranges onto Monaco's `FoldingRange`s with the Imports kind.
 */

/** A line that is a `<> filename` response reference. */
const RESPONSE_REF_LINE = /^\s*<>\s+\S/;

export interface PlainFoldRange {
  /** 1-based first line of the group. */
  start: number;
  /** 1-based last line of the group. */
  end: number;
}

/**
 * Runs of consecutive `<>` response-reference lines (they accumulate at
 * the end of a request block, newest first). Single lines are not worth
 * folding.
 */
export function foldingRangesFor(content: string): PlainFoldRange[] {
  const ranges: PlainFoldRange[] = [];
  const lines = content.split(/\r?\n/);
  let groupStart = -1;
  for (let i = 0; i <= lines.length; i += 1) {
    const isRef = i < lines.length && RESPONSE_REF_LINE.test(lines[i]);
    if (isRef && groupStart < 0) groupStart = i;
    if (!isRef && groupStart >= 0) {
      const end = i - 1; // last ref line of the group (0-based)
      if (end > groupStart) {
        ranges.push({ start: groupStart + 1, end: end + 1 });
      }
      groupStart = -1;
    }
  }
  return ranges;
}
