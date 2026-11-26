import { describe, expect, it } from "vitest";
import { foldingRangesFor } from "./httpFolding";

describe("foldingRangesFor", () => {
  it("folds a single run of ref lines into one range", () => {
    const content = [
      "###定时任务",
      "GET http://a/",
      "X-A: 1",
      "",
      "<> 2026-11-26T113949.200.json",
      "<> 2026-11-26T113403.200.json",
      "<> 2026-11-26T112013.200.json",
      "<> 2026-11-25T193224.200.json",
      "<> 2026-11-25T175411.200.json",
      "",
      "### 告警列表分页查询",
      "POST http://b",
      "",
    ].join("\n");
    const ranges = foldingRangesFor(content);
    expect(ranges).toHaveLength(1);
    expect(ranges[0].start).toBe(5);
    expect(ranges[0].end).toBe(9);
  });

  it("keeps groups separated by other content independent", () => {
    const content = [
      "### one",
      "GET http://a/",
      "",
      "<> a1.json",
      "<> a0.json",
      "",
      "### two",
      "GET http://b/",
      "",
      "<> b1.json",
      "<> b0.json",
      "",
    ].join("\n");
    const ranges = foldingRangesFor(content);
    expect(ranges).toHaveLength(2);
    expect([ranges[0].start, ranges[0].end]).toEqual([4, 5]);
    expect([ranges[1].start, ranges[1].end]).toEqual([10, 11]);
  });

  it("does not fold a lone ref line", () => {
    const content = ["### req", "GET http://a/", "", "<> only.json", ""].join("\n");
    expect(foldingRangesFor(content)).toEqual([]);
  });

  it("ignores >> directives, headers and ### separators", () => {
    const content = [
      "### req",
      "GET http://a/",
      ">> save.json",
      "",
      "<> r2.json",
      "<> r1.json",
      "### next",
      "GET http://b/",
    ].join("\n");
    const ranges = foldingRangesFor(content);
    expect(ranges).toHaveLength(1);
    expect([ranges[0].start, ranges[0].end]).toEqual([5, 6]);
  });

  it("handles CRLF content", () => {
    const content = "### req\r\nGET http://a/\r\n\r\n<> x.json\r\n<> y.json\r\n";
    const ranges = foldingRangesFor(content);
    expect(ranges).toHaveLength(1);
    expect([ranges[0].start, ranges[0].end]).toEqual([4, 5]);
  });

  it("returns nothing for content without refs", () => {
    expect(foldingRangesFor("### req\nGET http://a/\n")).toEqual([]);
    expect(foldingRangesFor("")).toEqual([]);
  });
});
