import { describe, expect, it } from "vitest";
import {
  encodeSemanticTokens,
  headerKeyRangesFromToml,
  headerKeyRangesFromYamlOrJson,
  type HeaderRange,
} from "./headersSemanticRanges";

function named(text: string, ranges: HeaderRange[]): Array<{ name: string; known: boolean }> {
  return ranges.map((range) => ({ name: text.slice(range.start, range.end), known: range.known }));
}

describe("headerKeyRangesFromYamlOrJson", () => {
  const yaml = [
    "# comment",
    "headers:",
    "  Content-Type: application/json",
    "  X-Client: httpc",
    "rules:",
    "  - method: POST",
    "    headers:",
    "      Authorization: 'Bearer x'",
    "      X-Request-Id: 1",
  ].join("\n");

  it("finds top-level and rule-level header keys", () => {
    expect(named(yaml, headerKeyRangesFromYamlOrJson(yaml))).toEqual([
      { name: "Content-Type", known: true },
      { name: "X-Client", known: false },
      { name: "Authorization", known: true },
      { name: "X-Request-Id", known: true },
    ]);
  });

  it("handles JSON (a YAML subset) and quoted keys", () => {
    const json =
      '{"headers":{"Content-Type":"application/json","X-Client":"httpc"},"rules":[{"headers":{"Authorization":"x"}}]}';
    expect(named(json, headerKeyRangesFromYamlOrJson(json))).toEqual([
      { name: "Content-Type", known: true },
      { name: "X-Client", known: false },
      { name: "Authorization", known: true },
    ]);
  });

  it("returns no ranges for a non-object document", () => {
    expect(headerKeyRangesFromYamlOrJson("just text")).toEqual([]);
  });
});

describe("headerKeyRangesFromToml", () => {
  const toml = [
    "[headers]",
    'Content-Type = "application/json"',
    'X-Client = "httpc"',
    "# Not-A-Header = 1",
    "[[rules]]",
    'method = "POST"',
    "[rules.headers]",
    'Authorization = "Bearer x"',
    "X-Trace = '1'",
    "[other]",
    'Ignored = "x"',
  ].join("\n");

  it("finds keys in header tables and ignores other tables/comments", () => {
    expect(named(toml, headerKeyRangesFromToml(toml))).toEqual([
      { name: "Content-Type", known: true },
      { name: "X-Client", known: false },
      { name: "Authorization", known: true },
      { name: "X-Trace", known: false },
    ]);
  });

  it("ignores keys inside multiline strings", () => {
    const text = [
      "[headers]",
      'X-Client = """',
      'Content-Type = "not-a-key"',
      '"""',
      'X-Trace = "ok"',
    ].join("\n");
    expect(named(text, headerKeyRangesFromToml(text))).toEqual([
      { name: "X-Client", known: false },
      { name: "X-Trace", known: false },
    ]);
  });
});

describe("encodeSemanticTokens", () => {
  it("emits delta-encoded token data", () => {
    const text = "ab\ncd";
    const ranges: HeaderRange[] = [
      { start: 0, end: 2, known: true },
      { start: 3, end: 5, known: false },
    ];
    expect(Array.from(encodeSemanticTokens(text, ranges))).toEqual([0, 0, 2, 0, 0, 1, 0, 2, 1, 0]);
  });

  it("drops empty and overlapping ranges", () => {
    const text = "abcdef";
    const ranges: HeaderRange[] = [
      { start: 0, end: 3, known: true },
      { start: 2, end: 4, known: false },
      { start: 3, end: 3, known: true },
    ];
    expect(Array.from(encodeSemanticTokens(text, ranges))).toEqual([0, 0, 3, 0, 0]);
  });
});
