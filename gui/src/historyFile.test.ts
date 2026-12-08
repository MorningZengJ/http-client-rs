import { describe, expect, it } from "vitest";
import { decodeHistoryFile, encodeHistoryFile } from "./historyFile";
import type { HistoryEntry, RunResult } from "./types";

function result(body: number[]): RunResult {
  return {
    selected_environment: null,
    request: {
      name: null,
      method: "GET",
      url: "http://x.test/",
      headers: [],
      body: null,
      line: 1,
      flags: { no_redirect: false, no_cookie_jar: false, no_auto_encoding: false },
      save_targets: [],
      extract: [],
    },
    response: {
      status: 200,
      reason: "OK",
      url: "http://x.test/",
      headers: [],
      body,
      elapsed: { secs: 0, nanos: 5 },
    },
    saved: [],
    logs: [],
  } as unknown as RunResult;
}

function entry(body: number[]): HistoryEntry {
  return {
    id: JSON.stringify(["/w/a.http", "GET", "http://x.test/"]),
    path: "/w/a.http",
    fileName: "a.http",
    ranAt: 1,
    result: result(body),
  };
}

describe("historyFile", () => {
  it("decodes the legacy v1 array form", () => {
    const entries = decodeHistoryFile(JSON.stringify([entry([1, 2, 3])]));
    expect(entries).toHaveLength(1);
    expect(entries[0].result.response.body).toEqual([1, 2, 3]);
  });

  it("round-trips bytes through the v2 base64 form", () => {
    const bytes = [0, 1, 2, 127, 128, 254, 255];
    const decoded = decodeHistoryFile(encodeHistoryFile([entry(bytes)]));
    expect(decoded).toHaveLength(1);
    expect(decoded[0].result.response.body).toEqual(bytes);
    expect(decoded[0].result.response.body_truncated).toBe(false);
  });

  it("truncates oversized bodies and keeps the original byte count", () => {
    const body = Array.from({ length: 1000 }, (_, index) => index % 256);
    const encoded = encodeHistoryFile([entry(body)], 5);
    const legacy = JSON.stringify([entry(body)]);
    expect(encoded.length).toBeLessThan(legacy.length);

    const decoded = decodeHistoryFile(encoded);
    expect(decoded[0].result.response.body).toEqual([0, 1, 2, 3, 4]);
    expect(decoded[0].result.response.body_bytes).toBe(1000);
    expect(decoded[0].result.response.body_truncated).toBe(true);
  });

  it("keeps an already-truncated entry's original size across re-encodes", () => {
    const first = decodeHistoryFile(encodeHistoryFile([entry([1, 2, 3])]))[0];
    first.result.response.body_bytes = 999;
    first.result.response.body_truncated = true;
    const decoded = decodeHistoryFile(encodeHistoryFile([first]))[0];
    expect(decoded.result.response.body_bytes).toBe(999);
    expect(decoded.result.response.body_truncated).toBe(true);
  });

  it("drops a v2 entry whose body is not valid base64", () => {
    const encoded = JSON.parse(encodeHistoryFile([entry([1])])) as {
      entries: { result: { response: { body_b64: string } } }[];
    };
    encoded.entries[0].result.response.body_b64 = "***not-base64***";
    expect(decodeHistoryFile(JSON.stringify(encoded))).toHaveLength(0);
  });
});
