import { describe, expect, it } from "vitest";
import { toCurl } from "./curl";
import type { HttpRequest } from "./types";

function request(overrides: Partial<HttpRequest> = {}): HttpRequest {
  return {
    name: null,
    method: "GET",
    url: "http://example.com/api",
    headers: [],
    body: null,
    line: 1,
    flags: { no_redirect: false, no_cookie_jar: false, no_auto_encoding: false },
    save_targets: [],
    extract: [],
    ...overrides,
  };
}

describe("toCurl", () => {
  it("renders a GET without body or headers", () => {
    expect(toCurl(request())).toBe(
      "curl -X GET -L 'http://example.com/api'",
    );
  });

  it("renders headers and a POST body", () => {
    const curl = toCurl(
      request({
        method: "POST",
        headers: [["Content-Type", "application/json"]],
        body: '{"a":1}',
      }),
    );
    expect(curl).toBe(
      "curl -X POST -H 'Content-Type: application/json' " +
        "--data-raw '{\"a\":1}' -L 'http://example.com/api'",
    );
  });

  it("escapes single quotes and keeps newlines inside the quotes", () => {
    const curl = toCurl(
      request({
        headers: [["X-Note", "it's"]],
        body: "line1\nline2",
      }),
    );
    expect(curl).toContain("-H 'X-Note: it'\\''s'");
    expect(curl).toContain("--data-raw 'line1\nline2'");
  });

  it("omits -L when no_redirect is set", () => {
    const curl = toCurl(
      request({ flags: { no_redirect: true, no_cookie_jar: false, no_auto_encoding: false } }),
    );
    expect(curl).not.toContain("-L");
  });

  it("omits the body flag for an empty string body", () => {
    expect(toCurl(request({ body: "" }))).not.toContain("--data-raw");
  });
});
