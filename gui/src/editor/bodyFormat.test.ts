import { describe, expect, it } from "vitest";
import { classifyBody, formatFormBody, formatJsonBody } from "./bodyFormat";

describe("formatJsonBody", () => {
  it("pretty-prints with two spaces", () => {
    expect(formatJsonBody('{"a":1}')).toEqual({
      ok: true,
      text: '{\n  "a": 1\n}',
    });
  });

  it("rejects invalid JSON", () => {
    const result = formatJsonBody('{"a":{{id}}}');
    expect(result.ok).toBe(false);
    if (!result.ok) expect(result.reason).toContain("JSON");
  });
});

describe("formatFormBody", () => {
  it("rewrites one key = value per line", () => {
    expect(formatFormBody("a=1&b=hello world", "\n")).toEqual({
      ok: true,
      text: "a = 1 &\nb = hello world",
    });
  });

  it("keeps equals signs inside values and drops empty segments", () => {
    expect(formatFormBody("token=a=b=c&&flag&x=", "\n")).toEqual({
      ok: true,
      text: "token = a=b=c &\nflag = &\nx =",
    });
  });

  it("uses the requested EOL and does not percent-encode", () => {
    expect(formatFormBody("name=IntelliJ %+ Client", "\r\n")).toEqual({
      ok: true,
      text: "name = IntelliJ %+ Client",
    });
    expect(formatFormBody("a=1&b=2", "\r\n")).toEqual({
      ok: true,
      text: "a = 1 &\r\nb = 2",
    });
  });

  it("rejects an empty body", () => {
    const result = formatFormBody("&&", "\n");
    expect(result.ok).toBe(false);
  });
});

describe("classifyBody", () => {
  it("trusts Content-Type values", () => {
    expect(classifyBody('{"a":1}', ["application/json"]).kind).toBe("json");
    expect(
      classifyBody("a=1&b=2", ["application/x-www-form-urlencoded"]).kind,
    ).toBe("form");
    expect(classifyBody("<a/>", ["application/xml"]).kind).toBe("xml");
    expect(classifyBody("<a/>", ["image/svg+xml"]).kind).toBe("xml");
    expect(classifyBody("{}", ["application/problem+json"]).kind).toBe("json");
  });

  it("sniffs when no useful content type is present", () => {
    expect(classifyBody('{"a":1}', []).kind).toBe("json");
    expect(classifyBody("[1]", ["text/plain"]).kind).toBe("json");
    expect(classifyBody("<root/>", []).kind).toBe("xml");
    expect(classifyBody("a=1&b=2", []).kind).toBe("form");
    expect(classifyBody("a=1", []).kind).toBe("form");
    expect(classifyBody("plain text", []).kind).toBe("unknown");
  });

  it("rejects HTML request bodies explicitly", () => {
    const result = classifyBody("<p>hi</p>", ["text/html"]);
    expect(result.kind).toBe("unknown");
    expect(result.skip).toContain("HTML");
  });
});
