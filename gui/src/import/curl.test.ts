import { describe, expect, it, vi } from "vitest";
import { normalizeCurlInput, parseCurl, type CurlToHar } from "./curl";

function harFor(entries: unknown[]): string {
  return JSON.stringify({
    log: { version: "1.2", entries: entries.map((request) => ({ request })) },
  });
}

const stub =
  (har: string, warnings: [string, string][] = []): CurlToHar =>
  () => [har, warnings];

describe("normalizeCurlInput", () => {
  it("normalizes CRLF and command continuations", () => {
    const input = "curl.exe 'https://x' ^\r\n -H 'A: b' ^\r\n";
    expect(normalizeCurlInput(input)).toBe("curl 'https://x' \\\n -H 'A: b' \\\n");
  });

  it("normalizes PowerShell backtick continuations", () => {
    expect(normalizeCurlInput("curl 'https://x' `\n -H 'A: b'")).toBe(
      "curl 'https://x' \\\n -H 'A: b'",
    );
  });
});

describe("parseCurl", () => {
  it("maps a basic request through the HAR intermediate", async () => {
    const converter = stub(
      harFor([
        {
          method: "POST",
          url: "https://api.test/items",
          queryString: [{ name: "q", value: "a b" }],
          headers: [
            { name: "Content-Type", value: "application/json" },
            { name: "Authorization", value: "Basic Ym9iOnB3" },
          ],
          postData: { mimeType: "application/json", text: '{"k":1}' },
        },
      ]),
    );
    const result = await parseCurl("curl https://api.test/items", converter);
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    const [req] = result.result.requests;
    expect(req.method).toBe("POST");
    expect(req.url).toBe("https://api.test/items?q=a%20b");
    expect(req.body).toBe('{\n  "k": 1\n}');
    expect(req.headers).toContainEqual(["Authorization", "Basic Ym9iOnB3"]);
    expect(result.result.title).toBe("curl-import");
  });

  it("imports every request emitted by the converter", async () => {
    const converter = stub(
      harFor([
        { method: "GET", url: "https://a.test/1" },
        { method: "GET", url: "https://b.test/2" },
      ]),
    );
    const result = await parseCurl("curl a; curl b", converter);
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(result.result.requests.map((req) => req.url)).toEqual([
      "https://a.test/1",
      "https://b.test/2",
    ]);
  });

  it("omits --data @file bodies and keeps the warning", async () => {
    const converter = stub(
      harFor([
        {
          method: "POST",
          url: "https://api.test/upload",
          postData: { mimeType: "", text: "@payload.json" },
        },
      ]),
      [["unsafe-data", 'the generated data content is wrong, "@payload.json"']],
    );
    const result = await parseCurl("curl -d @payload.json https://api.test/upload", converter);
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(result.result.requests[0].body).toBeNull();
    const codes = result.result.warnings.map((warning) => warning.code);
    expect(codes).toContain("fileBodySkipped");
    expect(codes).toContain("curlWarning");
  });

  it("returns curlParseFailed when the converter throws", async () => {
    const converter: CurlToHar = () => {
      throw new Error("bad command");
    };
    const result = await parseCurl("curl", converter);
    expect(result.ok).toBe(false);
    if (result.ok) return;
    expect(result.error.code).toBe("curlParseFailed");
    expect(result.error.detail).toContain("bad command");
  });

  it("returns noRequests for an empty HAR", async () => {
    const result = await parseCurl("curl", stub(harFor([])));
    expect(result.ok).toBe(false);
    if (result.ok) return;
    expect(result.error.code).toBe("noRequests");
  });

  it("rejects empty input", async () => {
    const result = await parseCurl("   ");
    expect(result.ok).toBe(false);
    if (result.ok) return;
    expect(result.error.code).toBe("emptyInput");
  });

  it("parses a real curl command with curlconverter", async (context) => {
    let converter: CurlToHar;
    try {
      const mod = await import("curlconverter");
      converter = (input) => mod.toHarStringWarn(input);
    } catch {
      // Native binding unavailable on this platform; mapping tests above
      // still cover our logic.
      context.skip();
      return;
    }
    const result = await parseCurl(
      "curl -X POST 'https://api.test/x?a=1' -H 'Content-Type: application/json' -d '{\"k\":1}' -u bob:pw",
      converter,
    );
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    const [req] = result.result.requests;
    expect(req.method).toBe("POST");
    expect(req.url).toBe("https://api.test/x?a=1");
    expect(req.headers).toContainEqual(["Authorization", "Basic Ym9iOnB3"]);
    expect(req.body).toBe('{\n  "k": 1\n}');
  });

  it("parses multiple shell commands with the real converter", async (context) => {
    let converter: CurlToHar;
    try {
      const mod = await import("curlconverter");
      converter = (input) => mod.toHarStringWarn(input);
    } catch {
      context.skip();
      return;
    }
    const result = await parseCurl("curl 'https://a.test/1'; curl 'https://b.test/2'", converter);
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(result.result.requests.map((req) => req.url)).toEqual([
      "https://a.test/1",
      "https://b.test/2",
    ]);
  });
});

describe("parseCurl error and warning boundaries", () => {
  it("rejects converter output that is not valid JSON", async () => {
    const result = await parseCurl("curl https://x/", () => ["{not json", []]);
    expect(result.ok).toBe(false);
    if (!result.ok) expect(result.error.code).toBe("curlParseFailed");
  });

  it("maps converter warnings into import warnings", async () => {
    const converter = stub(
      harFor([{ method: "GET", url: "https://x/", headers: [], queryString: [] }]),
      [["W1", "careful"]],
    );
    const result = await parseCurl("curl https://x/", converter);
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(result.result.warnings.some((warning) => warning.detail?.includes("W1: careful"))).toBe(
      true,
    );
  });

  it("treats BOM/whitespace-only input as empty", async () => {
    for (const input of ["", "   \n\t", "﻿"]) {
      const result = await parseCurl(input, () => ["", []]);
      expect(result.ok).toBe(false);
      if (!result.ok) expect(result.error.code).toBe("emptyInput");
    }
  });

  it("rejects HAR documents without entries and converters that throw", async () => {
    const noEntries = await parseCurl("curl https://x/", () => [JSON.stringify({ log: {} }), []]);
    expect(noEntries.ok).toBe(false);
    if (!noEntries.ok) {
      expect(noEntries.error.code).toBe("curlParseFailed");
      expect(noEntries.error.detail).toContain("missing HAR entries");
    }

    const thrown = await parseCurl("curl https://x/", () => {
      throw new Error("bad shell");
    });
    expect(thrown.ok).toBe(false);
    if (!thrown.ok) {
      expect(thrown.error.code).toBe("curlParseFailed");
      expect(thrown.error.detail).toContain("bad shell");
    }
  });

  it("reports a missing curlconverter runtime", async () => {
    vi.resetModules();
    vi.doMock("curlconverter", () => {
      throw new Error("no wasm");
    });
    try {
      const fresh = await import("./curl");
      const result = await fresh.parseCurl("curl https://x/");
      expect(result.ok).toBe(false);
      if (!result.ok) {
        expect(result.error.code).toBe("curlRuntimeMissing");
        expect(result.error.detail).toBeTruthy();
      }
    } finally {
      vi.doUnmock("curlconverter");
      vi.resetModules();
    }
  });
});
