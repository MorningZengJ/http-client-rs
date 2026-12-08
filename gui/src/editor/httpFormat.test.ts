import { afterAll, beforeAll, describe, expect, it } from "vitest";
import i18n from "../i18n";
import { formatFormBody, formatJsonBody } from "./bodyFormat";
import { formatHttpDocument, type HttpRunFormatter, type HttpSelection } from "./httpFormat";

beforeAll(async () => {
  await i18n.changeLanguage("zh-CN");
});
afterAll(async () => {
  await i18n.changeLanguage("en");
});

const formatRun: HttpRunFormatter = (text, kind, eol) => {
  if (kind === "json") return formatJsonBody(text);
  if (kind === "form") return formatFormBody(text, eol);
  return { ok: true, text };
};

function run(content: string, selection: HttpSelection | null = null, eol = "\n") {
  return formatHttpDocument(content, eol, selection, formatRun);
}

describe("formatHttpDocument — whole file", () => {
  it("formats bodies and normalizes request structure", async () => {
    const input = [
      "### login",
      "POST https://x/login",
      "Content-Type: application/json",
      "",
      '{"a":1}',
      "<> 1.json",
      "<> 2.json",
      "###",
      "GET https://x/me",
    ].join("\n");
    const result = await run(input);
    expect(result.mode).toBe("whole");
    expect(result.content).toBe(
      [
        "### login",
        "POST https://x/login",
        "Content-Type: application/json",
        "",
        "{",
        '  "a": 1',
        "}",
        "",
        "<> 1.json",
        "<> 2.json",
        "",
        "###",
        "GET https://x/me",
        "",
      ].join("\n"),
    );
    expect(result.foldLines).toEqual([9]);
  });

  it("preserves handler scripts and reports them as unsupported", async () => {
    const input = [
      "< {%",
      'request.variables.set("pet", "Bella")',
      "%}",
      "POST https://x/pets/{{pet}}",
      "> {%",
      'client.test("ok", () => client.assert(response.status === 200));',
      "%}",
      "",
      '{"name":"Bella"}',
    ].join("\n");
    const result = await run(input);
    expect(result.mode).toBe("whole");
    expect(result.content).toContain("request.variables.set");
    expect(result.content).toContain("response.status === 200");
    expect(result.skipped.some((skip) => skip.reason.includes("处理器脚本"))).toBe(true);
  });

  it("keeps a ### separator inside a script from splitting the block", async () => {
    const input = [
      "GET https://x/a",
      "> {%",
      "### not a request separator",
      "client.log(1);",
      "%}",
      "",
      "### real",
      "GET https://x/b",
    ].join("\n");
    const result = await run(input);
    // The first block is preserved (script unsupported); the second still
    // parses as its own request.
    expect(result.content).toContain("### not a request separator");
    expect(result.content).toContain("### real");
  });

  it("normalizes headers and blanks but keeps extra request gaps", async () => {
    const input = [
      "### a",
      "",
      "",
      "GET https://x   ",
      "Header:    value   ",
      "",
      "",
      '{"a":1}',
      "",
      "",
      "",
      "### b",
      "GET https://y",
    ].join("\n");
    const result = await run(input);
    expect(result.content).toBe(
      [
        "### a",
        "GET https://x",
        "Header: value",
        "",
        "{",
        '  "a": 1',
        "}",
        "",
        "",
        "",
        "### b",
        "GET https://y",
        "",
      ].join("\n"),
    );
  });

  it("adds a missing blank line between requests", async () => {
    const input = ["### a", "GET u", "", '{"a":1}', "### b", "GET v"].join("\n");
    const result = await run(input);
    expect(result.content).toBe(
      ["### a", "GET u", "", "{", '  "a": 1', "}", "", "### b", "GET v", ""].join("\n"),
    );
  });

  it("merges blank-separated <> lines into one group", async () => {
    const input = [
      "### a",
      "GET u",
      "Content-Type: application/json",
      "",
      '{"a":1}',
      "<> 1.json",
      "",
      "<> 2.json",
      "",
      "",
      "<> 3.json",
    ].join("\n");
    const result = await run(input);
    expect(result.content).toBe(
      [
        "### a",
        "GET u",
        "Content-Type: application/json",
        "",
        "{",
        '  "a": 1',
        "}",
        "",
        "<> 1.json",
        "<> 2.json",
        "<> 3.json",
        "",
      ].join("\n"),
    );
    expect(result.foldLines).toEqual([9]);
  });

  it("keeps directives in place and spaces them around <> groups", async () => {
    const input = [
      "### a",
      "POST u",
      "Content-Type: application/json",
      "",
      '{"a":1}',
      "<> r.json",
      ">> save.json",
    ].join("\n");
    const result = await run(input);
    expect(result.content).toBe(
      [
        "### a",
        "POST u",
        "Content-Type: application/json",
        "",
        "{",
        '  "a": 1',
        "}",
        "",
        "<> r.json",
        "",
        ">> save.json",
        "",
      ].join("\n"),
    );
    expect(result.foldLines).toEqual([]);
  });

  it("skips bodies containing < file references", async () => {
    const input = [
      "### a",
      "POST u",
      "Content-Type: application/json",
      "",
      "< ./payload.json",
    ].join("\n");
    const result = await run(input);
    expect(result.content).toBe(`${input}
`);
    expect(result.skipped).toHaveLength(1);
    expect(result.skipped[0].reason).toContain("file");
  });

  it("does not mistake XML roots for file references", async () => {
    const input = [
      "### a",
      "POST u",
      "Content-Type: application/xml",
      "",
      "<root><x/></root>",
    ].join("\n");
    const result = await run(input);
    expect(result.content).toBe(`${input}
`);
    expect(result.skipped).toEqual([]);
  });

  it("skips HTML request bodies explicitly", async () => {
    const input = ["### a", "POST u", "Content-Type: text/html", "", "<p>hi</p>"].join("\n");
    const result = await run(input);
    expect(result.content).toBe(`${input}
`);
    expect(result.skipped[0].reason).toContain("HTML");
  });

  it("treats header-like text after the blank as body, not headers", async () => {
    const input = ["### a", "GET u", "", "X-Test: 1"].join("\n");
    const result = await run(input);
    expect(result.content).toBe(`${input}
`);
    expect(result.skipped[0].reason).toContain("无法识别");
  });

  it("trims leading/trailing file blanks and keeps one final newline", async () => {
    const input = "\n\n### a\nGET u\n\n\n";
    const result = await run(input);
    expect(result.content).toBe("### a\nGET u\n");
  });

  it("preserves CRLF", async () => {
    const input = '### a\r\nGET u\r\n\r\n{"a":1}\r\n';
    const result = await run(input, null, "\r\n");
    expect(result.content).toBe('### a\r\nGET u\r\n\r\n{\r\n  "a": 1\r\n}\r\n');
  });

  it("keeps invalid JSON raw and reports it", async () => {
    const input = ["### a", "POST u", "Content-Type: application/json", "", '{"a":1'].join("\n");
    const result = await run(input);
    expect(result.skipped[0].reason).toContain("JSON");
    expect(result.content).toBe(`${input}
`);
  });

  it("is idempotent", async () => {
    const input = ["### a", "GET u", "", '{"a":1}', "<> 1.json", "<> 2.json"].join("\n");
    const first = await run(input);
    expect(first.content).not.toBeNull();
    const second = await run(first.content as string);
    expect(second.content).toBeNull();
    expect(second.foldLines).toEqual(first.foldLines);
  });

  it("preserves a UTF-8 BOM", async () => {
    const BOM = String.fromCharCode(0xfeff);
    const input = `${BOM}\n### a\nGET u\n\n\n`;
    const result = await run(input);
    expect(result.content).toBe(`${BOM}### a\nGET u\n`);
  });

  it("does not insert blanks between consecutive ### blocks", async () => {
    const input = ["###", "###", "GET u"].join("\n");
    const result = await run(input);
    expect(result.content).toBe(`${input}\n`);
  });
});

describe("formatHttpDocument — selection", () => {
  const input = [
    "### a",
    "POST u",
    "Content-Type: application/json",
    "",
    '{"a":1}',
    "<> r.json",
  ].join("\n");

  const selection = (startLine: number, endLine = startLine): HttpSelection => ({
    startLine,
    startColumn: 1,
    endLine,
    endColumn: 1,
  });

  it("formats only the body when the selection stays inside a run", async () => {
    const result = await run(input, selection(5));
    expect(result.mode).toBe("body");
    expect(result.content).toBeNull();
    expect(result.edits).toEqual([{ startLine: 5, endLine: 5, text: '{\n  "a": 1\n}' }]);
    expect(result.foldLines).toEqual([]);
  });

  it("expands a selection in headers to the whole request block", async () => {
    const result = await run(input, selection(2));
    expect(result.mode).toBe("blocks");
    expect(result.content).toContain('{\n  "a": 1\n}');
    expect(result.content).toContain("\n\n<> r.json");
  });

  it("returns a message when the selection misses every request", async () => {
    const withComment = ["# top", "### a", "GET u"].join("\n");
    const result = await run(withComment, selection(1));
    expect(result.mode).toBe("none");
    expect(result.message).toContain("选中区域");
  });

  it("reports absolute fold lines for block selections", async () => {
    const twoBlocks = [
      "### a",
      "GET u",
      "",
      '{"a":1}',
      "<> 1.json",
      "<> 2.json",
      "",
      "### b",
      "GET v",
    ].join("\n");
    const result = await run(twoBlocks, selection(2, 3));
    expect(result.mode).toBe("blocks");
    expect(result.foldLines).toEqual([8]);
  });

  it("leaves blocks outside the selection untouched", async () => {
    const twoBlocks = ["### a", "GET u", "", '{"a":1}', "### b", "", "", '{"b":2}'].join("\n");
    const result = await run(twoBlocks, selection(1, 2));
    expect(result.mode).toBe("blocks");
    expect(result.content).toBe(
      ["### a", "GET u", "", "{", '  "a": 1', "}", "", "### b", "", "", '{"b":2}'].join("\n"),
    );
  });

  it("keeps WebSocket message blocks intact", async () => {
    const input = [
      "WEBSOCKET ws://127.0.0.1:9000/ws",
      "",
      "===",
      "hello",
      "=== wait-for-server",
      "second",
      "",
    ].join("\n");
    const result = await run(input);
    expect(result.content === null ? input : result.content).toBe(input);
    expect(result.skipped).toEqual([]);
  });
});

describe("formatHttpDocument — common block", () => {
  it("preserves the file-level common block instead of treating it as a request", async () => {
    const input = [
      "={%",
      'import { label } from "./helper.js";',
      "%}",
      "",
      "GET https://x/a",
      "",
    ].join("\n");
    const result = await run(input);
    expect(result.errors).toEqual([]);
    expect(result.skipped.length).toBeGreaterThan(0);
    expect(result.content === null ? input : result.content).toContain(
      'import { label } from "./helper.js";',
    );
  });
});

describe("formatHttpDocument — structural edge cases", () => {
  it("handles empty files, comment-only files and empty header values", async () => {
    const empty = await run("");
    expect(empty.mode).toBe("none");
    expect(empty.message).toContain("空");

    const comments = await run("# just a comment\n// another\n");
    expect(comments.mode).toBe("none");

    const header = await run("GET u\nX-Empty:   \n");
    expect(header.content).toBe("GET u\nX-Empty:\n");
  });

  it("drops blank lines between a heading and its request", async () => {
    const result = await run("### a\n\n\nGET u\n");
    expect(result.content).toBe("### a\nGET u\n");
  });

  it("reports misplaced file refs and directives as block errors", async () => {
    const beforeRequest = await run("< ./body.json\nGET u\n");
    expect(beforeRequest.mode).toBe("none");

    for (const input of ["GET u\n> bad\n", "GET u\nnot-a-header\n", "GET u\n\n> worst\n"]) {
      const result = await run(input);
      expect(result.errors, input).toHaveLength(1);
      expect(result.content === null ? input : result.content).toContain(input.split("\n")[1]);
    }
  });

  it("treats single-line and unclosed scripts as opaque blocks", async () => {
    const singleInput = "GET u\n> {% client.log(1); %}\n";
    const single = await run(singleInput);
    expect(single.skipped.length).toBeGreaterThan(0);
    expect(single.content ?? singleInput).toContain("> {% client.log(1); %}");

    const unclosedInput = "GET u\n> {%\nclient.log(1)\n";
    const unclosed = await run(unclosedInput);
    expect(unclosed.skipped.length).toBeGreaterThan(0);
    expect(unclosed.content ?? unclosedInput).toContain("client.log(1)");
  });

  it("splits body runs around scripts and keeps script blocks verbatim", async () => {
    const input = [
      "GET u",
      "X-H: 1",
      "< {%",
      "client.log(1);",
      "%}",
      "",
      '{"a":1}',
      "> {%",
      "client.log(2);",
      "%}",
      '{"b":2}',
    ].join("\n");
    const result = await run(input);
    expect(result.skipped.some((skip) => skip.reason.includes("脚本"))).toBe(true);
    expect(result.content ?? "").toContain("client.log(2);");
    expect(result.content ?? "").toContain('{"b":2}');
  });

  it("trims blank lines at the start of a body section", async () => {
    const result = await run('POST u\n\n\n\n{"a":1}\n');
    expect(result.content).toBe('POST u\n\n{\n  "a": 1\n}\n');
  });
});
