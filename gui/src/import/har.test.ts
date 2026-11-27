import { describe, expect, it } from "vitest";
import { parseHar } from "./har";
import { renderImportedHttp } from "./renderHttp";

function har(entries: unknown[], creator = "DevTools"): string {
  return JSON.stringify({
    log: { version: "1.2", creator: { name: creator }, entries },
  });
}

describe("parseHar", () => {
  it("maps methods, headers, cookies and JSON bodies", () => {
    const result = parseHar(
      har([
        {
          request: {
            method: "POST",
            url: "https://api.test/items",
            headers: [
              { name: ":authority", value: "api.test" },
              { name: "Content-Length", value: "9" },
              { name: "Content-Type", value: "application/json" },
              { name: "Cookie", value: "a=1" },
            ],
            cookies: [{ name: "a", value: "1" }],
            postData: {
              mimeType: "application/json",
              text: '{"ok":true}',
            },
          },
        },
      ]),
    );
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(result.result.title).toBe("DevTools");
    const [req] = result.result.requests;
    expect(req.method).toBe("POST");
    expect(req.headers).toEqual([
      ["Content-Type", "application/json"],
      ["Cookie", "a=1"],
    ]);
    expect(req.body).toBe('{\n  "ok": true\n}');
  });

  it("rebuilds cookies when the header was split out (cURL HAR)", () => {
    const result = parseHar(
      har([
        {
          request: {
            method: "GET",
            url: "https://api.test/",
            cookies: [
              { name: "a", value: "1" },
              { name: "b", value: "2" },
            ],
          },
        },
      ]),
    );
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(result.result.requests[0].headers).toContainEqual([
      "Cookie",
      "a=1; b=2",
    ]);
  });

  it("rebuilds a query string that was split off the URL", () => {
    const result = parseHar(
      har([
        {
          request: {
            method: "GET",
            url: "https://api.test/search",
            queryString: [
              { name: "q", value: "hello world" },
              { name: "token", value: "{{token}}" },
            ],
          },
        },
      ]),
    );
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(result.result.requests[0].url).toBe(
      "https://api.test/search?q=hello%20world&token={{token}}",
    );
  });

  it("does not append queryString when the URL already has a query", () => {
    const result = parseHar(
      har([
        {
          request: {
            method: "GET",
            url: "https://api.test/search?q=1",
            queryString: [{ name: "q", value: "1" }],
          },
        },
      ]),
    );
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(result.result.requests[0].url).toBe("https://api.test/search?q=1");
  });

  it("turns urlencoded params into the form layout", () => {
    const result = parseHar(
      har([
        {
          request: {
            method: "POST",
            url: "https://api.test/form",
            headers: [{ name: "Content-Type", value: "application/x-www-form-urlencoded" }],
            postData: {
              mimeType: "application/x-www-form-urlencoded",
              params: [
                { name: "a", value: "1" },
                { name: "b", value: "x y" },
              ],
            },
          },
        },
      ]),
    );
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(result.result.requests[0].body).toBe("a = 1 &\nb = x y");
  });

  it("decodes urlencoded text without params instead of double-encoding", () => {
    const result = parseHar(
      har([
        {
          request: {
            method: "POST",
            url: "https://api.test/form",
            postData: {
              mimeType: "application/x-www-form-urlencoded",
              text: "a=1&b=x%20y",
            },
          },
        },
      ]),
    );
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    const req = result.result.requests[0];
    expect(req.body).toBe("a = 1 &\nb = x y");
    expect(req.headers).toContainEqual([
      "Content-Type",
      "application/x-www-form-urlencoded",
    ]);
  });

  it("skips binary text bodies with warnings", () => {
    const result = parseHar(
      har([
        {
          request: {
            method: "POST",
            url: "https://api.test/blob",
            postData: {
              mimeType: "application/octet-stream",
              text: "not-really-text",
            },
          },
        },
      ]),
    );
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(result.result.requests[0].body).toBeNull();
    expect(result.result.warnings.map((warning) => warning.code)).toContain(
      "binaryBodySkipped",
    );
  });

  it("skips multipart and base64 bodies with warnings", () => {
    const result = parseHar(
      har([
        {
          request: {
            method: "POST",
            url: "https://api.test/upload",
            postData: {
              mimeType: "multipart/form-data; boundary=x",
              params: [{ name: "file", fileName: "a.bin" }],
            },
          },
        },
        {
          request: {
            method: "POST",
            url: "https://api.test/binary",
            postData: { mimeType: "application/octet-stream", text: "AA==", encoding: "base64" },
          },
        },
      ]),
    );
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(result.result.requests.map((req) => req.body)).toEqual([null, null]);
    const codes = result.result.warnings.map((warning) => warning.code);
    expect(codes).toContain("multipartSkipped");
    expect(codes).toContain("binaryBodySkipped");
  });

  it("skips WebSocket entries", () => {
    const result = parseHar(
      har([
        { _webSocketMessages: [{}], request: { method: "GET", url: "wss://x" } },
        { request: { method: "GET", url: "https://api.test/ok" } },
      ]),
    );
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(result.result.requests).toHaveLength(1);
  });

  it("rejects invalid documents", () => {
    expect(parseHar("{}").ok).toBe(false);
    expect(parseHar("{not json").ok).toBe(false);
    expect(parseHar("").ok).toBe(false);
  });

  it("renders a valid .http document end to end", () => {
    const result = parseHar(
      har([
        {
          request: {
            method: "GET",
            url: "https://api.test/hello",
            headers: [{ name: "Accept", value: "text/plain" }],
          },
        },
      ]),
    );
    if (!result.ok) throw new Error("parse failed");
    const rendered = renderImportedHttp(result.result.requests);
    expect(rendered.text).toBe(
      "### GET /hello\nGET https://api.test/hello\nAccept: text/plain\n",
    );
  });
});
