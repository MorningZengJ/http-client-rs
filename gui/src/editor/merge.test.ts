import { describe, expect, it } from "vitest";
import {
  analyzeMerge,
  buildConflictResult,
  countUnresolved,
  detectEol,
  hasMarkerNoise,
  joinLines,
  mergeTooLarge,
  resolveAllConflicts,
  resolveConflictBlock,
  scanConflictBlocks,
  splitLines,
} from "./merge";

describe("merge line handling", () => {
  it("splits and rejoins without changing bytes", () => {
    const samples = [
      "",
      "a",
      "a\n",
      "a\nb",
      "a\r\nb\r\n",
      "a\rb\r",
      "a\nb\r\nc",
      "\n",
      "\r\n",
    ];
    for (const sample of samples) {
      expect(joinLines(splitLines(sample))).toBe(sample);
    }
  });

  it("detects the dominant line ending", () => {
    expect(detectEol("a\nb\n")).toBe("\n");
    expect(detectEol("a\r\nb\r\n")).toBe("\r\n");
    expect(detectEol("a\r\nb\r\nc\n")).toBe("\r\n");
    expect(detectEol("")).toBe("\n");
  });
});

describe("analyzeMerge", () => {
  it("merges edits to different regions cleanly", () => {
    const base = "a\nb\nc\nd\n";
    const ours = "a\nB\nc\nd\n";
    const theirs = "a\nb\nc\nD\n";
    const result = analyzeMerge(base, ours, theirs);
    expect(result.clean).toBe(true);
    expect(result.conflicts).toEqual([]);
    expect(result.merged).toBe("a\nB\nc\nD\n");
  });

  it("recognizes identical edits as a false conflict", () => {
    const result = analyzeMerge("a\nb\nc\n", "a\nX\nc\n", "a\nX\nc\n");
    expect(result.clean).toBe(true);
    expect(result.merged).toBe("a\nX\nc\n");
  });

  it("reports overlapping edits as a conflict with both sides", () => {
    const result = analyzeMerge("a\nb\nc\n", "a\nX\nc\n", "a\nY\nc\n");
    expect(result.clean).toBe(false);
    expect(result.merged).toBeNull();
    expect(result.conflicts).toHaveLength(1);
    expect(result.conflicts[0]!.a.join("")).toBe("X\n");
    expect(result.conflicts[0]!.b.join("")).toBe("Y\n");
  });

  it("preserves CRLF and a missing final newline", () => {
    const crlf = analyzeMerge(
      "a\r\nb\r\nc\r\nd\r\n",
      "a\r\nB\r\nc\r\nd\r\n",
      "a\r\nb\r\nc\r\nD\r\n",
    );
    expect(crlf.clean).toBe(true);
    expect(crlf.merged).toBe("a\r\nB\r\nc\r\nD\r\n");

    const noFinalNewline = analyzeMerge("a\nb\nc", "A\nb\nc", "a\nb\nC");
    expect(noFinalNewline.clean).toBe(true);
    expect(noFinalNewline.merged).toBe("A\nb\nC");
  });
});

describe("conflict marker result", () => {
  const analysis = analyzeMerge("a\nb\nc\n", "a\nX\nc\n", "a\nY\nc\n");

  it("builds a marker block that can be scanned", () => {
    const text = buildConflictResult(analysis);
    expect(text).toContain("<<<<<<< MINE #1");
    expect(text).toContain("======= #1");
    expect(text).toContain(">>>>>>> DISK #1");
    const blocks = scanConflictBlocks(text);
    expect(blocks).toHaveLength(1);
    expect(blocks[0]!.mine.join("")).toBe("X\n");
    expect(blocks[0]!.theirs.join("")).toBe("Y\n");
    expect(countUnresolved(text)).toBe(1);
    expect(hasMarkerNoise(text)).toBe(false);
  });

  it("resolves one block with either side", () => {
    const text = buildConflictResult(analysis);
    expect(resolveConflictBlock(text, 1, "mine")).toBe("a\nX\nc\n");
    expect(resolveConflictBlock(text, 1, "disk")).toBe("a\nY\nc\n");
  });

  it("resolves all blocks with one side", () => {
    const two = analyzeMerge(
      "a\nb\nc\nd\ne\n",
      "a\nX\nc\nY\ne\n",
      "a\nP\nc\nQ\ne\n",
    );
    const text = buildConflictResult(two);
    expect(scanConflictBlocks(text)).toHaveLength(2);
    expect(hasMarkerNoise(text)).toBe(false);
    expect(resolveAllConflicts(text, "mine")).toBe("a\nX\nc\nY\ne\n");
    expect(resolveAllConflicts(text, "disk")).toBe("a\nP\nc\nQ\ne\n");
  });

  it("treats malformed markers as noise and blocks nothing automatically", () => {
    const text = buildConflictResult(analysis);
    const malformed = text.replace(">>>>>>> DISK #1", ">>>>>>> DISK #2");
    expect(scanConflictBlocks(malformed)).toHaveLength(0);
    expect(hasMarkerNoise(malformed)).toBe(true);
  });

  it("uses CRLF for marker lines when the file does", () => {
    const crlf = analyzeMerge(
      "a\r\nb\r\nc\r\n",
      "a\r\nX\r\nc\r\n",
      "a\r\nY\r\nc\r\n",
    );
    const text = buildConflictResult(crlf);
    expect(text).toContain("<<<<<<< MINE #1\r\n");
    expect(text).toContain("======= #1\r\n");
    expect(text).toContain(">>>>>>> DISK #1\r\n");
    expect(resolveConflictBlock(text, 1, "mine")).toBe("a\r\nX\r\nc\r\n");
  });
});

describe("mergeTooLarge", () => {
  it("rejects files above the configured bounds", () => {
    expect(mergeTooLarge("a", "b", "c")).toBe(false);
    expect(mergeTooLarge("x".repeat(2 * 1024 * 1024 + 1))).toBe(true);
    expect(mergeTooLarge(`${"line\n".repeat(50_001)}`)).toBe(true);
  });
});
