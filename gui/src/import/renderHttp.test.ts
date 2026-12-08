import { describe, expect, it } from "vitest";
import {
  appendHttpText,
  detectEol,
  renderImportedHttp,
  sanitizeFileStem,
  sanitizeRequestName,
} from "./renderHttp";
import type { ImportedRequest } from "./model";

function request(overrides: Partial<ImportedRequest> = {}): ImportedRequest {
  return {
    name: "request",
    method: "GET",
    url: "https://example.com",
    headers: [],
    body: null,
    ...overrides,
  };
}

describe("renderImportedHttp", () => {
  it("renders a bare GET request", () => {
    const { text, warnings } = renderImportedHttp([request()]);
    expect(text).toBe("### request\nGET https://example.com\n");
    expect(warnings).toEqual([]);
  });

  it("renders headers and a body with one blank line", () => {
    const { text } = renderImportedHttp([
      request({
        name: "create",
        method: "post",
        url: "https://example.com/items",
        headers: [["Content-Type", "application/json"]],
        body: '{\n  "a": 1\n}',
      }),
    ]);
    expect(text).toBe(
      '### create\nPOST https://example.com/items\nContent-Type: application/json\n\n{\n  "a": 1\n}\n',
    );
  });

  it("separates blocks with exactly one blank line", () => {
    const { text } = renderImportedHttp([request({ name: "one" }), request({ name: "two" })]);
    expect(text).toBe("### one\nGET https://example.com\n\n### two\nGET https://example.com\n");
  });

  it("makes duplicate names unambiguous", () => {
    const { text } = renderImportedHttp([
      request({ name: "same" }),
      request({ name: "same" }),
      request({ name: "same" }),
    ]);
    expect(text).toContain("### same\n");
    expect(text).toContain("### same (2)\n");
    expect(text).toContain("### same (3)\n");
  });

  it("drops Content-Length and invalid header names with warnings", () => {
    const { text, warnings } = renderImportedHttp([
      request({
        headers: [
          ["Content-Length", "42"],
          [":authority", "example.com"],
          ["X-Ok", "1"],
        ],
      }),
    ]);
    expect(text).toContain("X-Ok: 1\n");
    expect(text).not.toContain("Content-Length");
    expect(text).not.toContain(":authority");
    expect(warnings.map((warning) => warning.code)).toEqual(["headerDropped", "headerDropped"]);
  });

  it("sanitizes newlines in header values", () => {
    const { text, warnings } = renderImportedHttp([request({ headers: [["X-Test", "a\r\nb"]] })]);
    expect(text).toContain("X-Test: a b\n");
    expect(warnings[0].code).toBe("headerSanitized");
  });

  it("warns about body lines that the parser treats as structure", () => {
    const { warnings } = renderImportedHttp([request({ body: "### not a real body line" })]);
    expect(warnings.some((warning) => warning.code === "bodyDirectiveConflict")).toBe(true);
  });

  it("warns when the first body line is a comment", () => {
    const { warnings } = renderImportedHttp([request({ body: "# leading comment\nreal body" })]);
    expect(warnings.some((warning) => warning.code === "bodyDirectiveConflict")).toBe(true);
  });

  it("skips requests without a URL", () => {
    const { text, warnings } = renderImportedHttp([
      request({ url: "  " }),
      request({ name: "kept" }),
    ]);
    expect(text).toBe("### kept\nGET https://example.com\n");
    expect(warnings[0].code).toBe("emptyUrl");
  });

  it("warns once for directive and file-reference body lines", () => {
    const { warnings } = renderImportedHttp([
      request({
        body: "> extract\n> again\n\n< ./f.json\n< ./g.json\nplain",
      }),
    ]);
    const conflicts = warnings.filter((warning) => warning.code === "bodyDirectiveConflict");
    expect(conflicts).toHaveLength(2);
    expect(conflicts.map((warning) => warning.params?.token)).toEqual([">", "< file"]);
  });

  it("renders nothing for an empty request list", () => {
    expect(renderImportedHttp([])).toEqual({ text: "", warnings: [] });
  });
});

describe("appendHttpText", () => {
  it("appends at the tail with one blank line", () => {
    const existing = "### a\nGET https://a\n";
    const incoming = "### b\nGET https://b\n";
    expect(appendHttpText(existing, incoming, "tail")).toBe(
      "### a\nGET https://a\n\n### b\nGET https://b\n",
    );
  });

  it("inserts at the head with one blank line", () => {
    const existing = "### a\nGET https://a\n";
    const incoming = "### b\nGET https://b\n";
    expect(appendHttpText(existing, incoming, "head")).toBe(
      "### b\nGET https://b\n\n### a\nGET https://a\n",
    );
  });

  it("normalizes incoming EOLs to the target EOL", () => {
    const existing = "### a\r\nGET https://a\r\n";
    expect(appendHttpText(existing, "### b\nGET https://b\n", "tail", "\r\n")).toBe(
      "### a\r\nGET https://a\r\n\r\n### b\r\nGET https://b\r\n",
    );
  });

  it("keeps the BOM first for head insertion", () => {
    const existing = "\uFEFF### a\nGET https://a\n";
    expect(appendHttpText(existing, "### b\nGET https://b\n", "head")).toBe(
      "\uFEFF### b\nGET https://b\n\n### a\nGET https://a\n",
    );
  });

  it("returns the incoming block for an empty buffer", () => {
    expect(appendHttpText("", "### b\nGET https://b\n", "tail")).toBe("### b\nGET https://b\n");
  });

  it("ignores an empty incoming block", () => {
    const existing = "### a\nGET https://a\n";
    expect(appendHttpText(existing, "  \n", "head")).toBe(existing);
  });
});

describe("helpers", () => {
  it("detects CRLF and LF buffers", () => {
    expect(detectEol("a\r\nb")).toBe("\r\n");
    expect(detectEol("a\nb")).toBe("\n");
    expect(detectEol("single line")).toBe("\n");
  });

  it("sanitizes file stems without creating paths", () => {
    expect(sanitizeFileStem("My API / v1")).toBe("My API - v1");
    expect(sanitizeFileStem(" bad:name? ")).toBe("bad-name-");
    expect(sanitizeFileStem("")).toBe("imported");
  });

  it("falls back to method and path for empty names", () => {
    expect(sanitizeRequestName("", "get", "https://x.test/a?b=1")).toBe("GET /a?b=1");
    expect(sanitizeRequestName("", "get", "{{baseUrl}}/x")).toBe("GET {{baseUrl}}/x");
  });
});
