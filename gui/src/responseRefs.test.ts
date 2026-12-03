import { describe, expect, it } from "vitest";
import { collectResponseRefs, insertResponseRefs, responseRefSignature } from "./responseRefs";
import type { RunResult } from "./types";

function resultWith(line: number, autoSavedPath: string | null | undefined): RunResult {
  return {
    selected_environment: null,
    request: {
      name: null,
      method: "GET",
      url: "http://a/",
      headers: [],
      body: null,
      line,
      flags: { no_redirect: false, no_cookie_jar: false, no_auto_encoding: false },
      save_targets: [],
      extract: [],
    },
    response: {
      status: 200,
      reason: "OK",
      url: "http://a/",
      headers: [],
      body: [],
      elapsed: { secs: 0, nanos: 1 },
    },
    saved: [],
    auto_saved: autoSavedPath == null ? autoSavedPath : { path: autoSavedPath, written: true },
    logs: [],
  };
}

describe("responseRefSignature", () => {
  it("changes only when <> reference lines change", () => {
    const base = "### req\nGET http://a/\n\n<> a.json\n<> b.json\n";
    expect(responseRefSignature(base)).toBe(responseRefSignature(base));
    expect(responseRefSignature(base)).toBe("<> a.json\u0000<> b.json");

    const ordinaryEdit = "### req\nGET http://b/\nX-A: 1\n\n<> a.json\n<> b.json\n";
    expect(responseRefSignature(ordinaryEdit)).toBe(responseRefSignature(base));

    expect(responseRefSignature("### req\nGET http://a/\n")).toBe("");
    expect(responseRefSignature("GET http://a/\n\n<>\n")).toBe("");
    expect(responseRefSignature(base)).not.toBe(
      responseRefSignature("GET http://a/\n\n<> a.json\n"),
    );
  });
});

describe("collectResponseRefs", () => {
  it("keeps only auto-saved results and takes the basename", () => {
    const refs = collectResponseRefs([
      resultWith(1, "C:\\dir\\2026-11-25T170253.200.json"),
      resultWith(5, null),
      resultWith(9, undefined),
      resultWith(12, "/unix/dir/2026-11-25T180000.500.json"),
    ]);
    expect(refs).toEqual([
      { line: 1, filename: "2026-11-25T170253.200.json" },
      { line: 12, filename: "2026-11-25T180000.500.json" },
    ]);
  });

  it("dedupes by (line, filename)", () => {
    const refs = collectResponseRefs([
      resultWith(3, "a.json"),
      resultWith(3, "a.json"),
      resultWith(3, "b.json"),
    ]);
    expect(refs).toEqual([
      { line: 3, filename: "a.json" },
      { line: 3, filename: "b.json" },
    ]);
  });
});

describe("insertResponseRefs", () => {
  const DOC = [
    "### first",
    "GET http://a/",
    "X-A: 1",
    "",
    "### second",
    "POST http://b",
    "",
    "{}",
    "",
    "### third",
    "GET http://c",
    "",
  ].join("\n");

  it("appends at the block end when the block has no refs", () => {
    const out = insertResponseRefs(DOC, [{ line: 2, filename: "x.json" }]);
    expect(out.content).toBe(
      [
        "### first",
        "GET http://a/",
        "X-A: 1",
        "",
        "<> x.json",
        "### second",
        "POST http://b",
        "",
        "{}",
        "",
        "### third",
        "GET http://c",
        "",
      ].join("\n"),
    );
    expect(out.foldLines).toEqual([5]);
  });

  it("places a new ref above existing refs (newest first)", () => {
    const doc = [
      "### req",
      "POST http://b",
      "",
      "{}",
      "",
      "<> 2026-11-20T153514.200.json",
      "",
      "### next",
      "GET http://c",
      "",
    ].join("\n");
    const out = insertResponseRefs(doc, [{ line: 2, filename: "2026-11-25T170253.200.json" }]);
    expect(out.content).toContain(
      [
        "{}",
        "",
        "<> 2026-11-25T170253.200.json",
        "<> 2026-11-20T153514.200.json",
        "",
        "### next",
      ].join("\n"),
    );
    // Fold line = the group head (the newest ref, 1-based).
    expect(out.foldLines).toEqual([6]);
  });

  it("skips a filename already referenced in the block", () => {
    const doc = ["### req", "GET http://a/", "", "<> x.json", ""].join("\n");
    const out = insertResponseRefs(doc, [{ line: 2, filename: "x.json" }]);
    expect(out.content).toBe(doc);
    expect(out.foldLines).toEqual([]);
  });

  it("handles run-all batches across blocks without crossing them", () => {
    const out = insertResponseRefs(DOC, [
      { line: 2, filename: "first.json" },
      { line: 6, filename: "second.json" },
      { line: 11, filename: "third.json" },
      { line: 999, filename: "stale.json" }, // out of range → skipped
    ]);
    expect(out.content).toBe(
      [
        "### first",
        "GET http://a/",
        "X-A: 1",
        "",
        "<> first.json",
        "### second",
        "POST http://b",
        "",
        "{}",
        "",
        "<> second.json",
        "### third",
        "GET http://c",
        "<> third.json",
        "",
      ].join("\n"),
    );
    expect(out.content).not.toContain("stale.json");
    // Descending application order: one fold line per real insertion.
    expect(out.foldLines).toEqual([12, 10, 5]);
  });

  it("keeps CRLF line endings", () => {
    const doc = "### req\r\nGET http://a/\r\n\r\n";
    const out = insertResponseRefs(doc, [{ line: 2, filename: "x.json" }]);
    expect(out.content).toBe("### req\r\nGET http://a/\r\n\r\n<> x.json\r\n");
    expect(out.foldLines).toEqual([4]);
  });

  it("preserves a trailing newline at EOF", () => {
    const doc = "### req\nGET http://a/\n\n";
    const out = insertResponseRefs(doc, [{ line: 2, filename: "x.json" }]);
    expect(out.content.endsWith("\n")).toBe(true);
    expect(out.content).toContain("<> x.json");
  });

  it("returns content unchanged for an empty ref list", () => {
    expect(insertResponseRefs(DOC, [])).toEqual({ content: DOC, foldLines: [] });
  });
});
