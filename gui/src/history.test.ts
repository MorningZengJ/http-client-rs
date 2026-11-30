import { describe, expect, it } from "vitest";
import { sanitizeHistory } from "./history";

/** Minimal RunResult JSON — only the fields isRunResult checks. */
const baseResult = {
  selected_environment: null,
  request: {
    name: null,
    method: "GET",
    url: "http://x.test/",
    headers: [],
    body: null,
    line: 1,
    flags: {},
    save_targets: [],
    extract: [],
  },
  response: {
    status: 200,
    reason: "OK",
    url: "http://x.test/",
    headers: [],
    body: [],
    elapsed: { secs: 0, nanos: 5 },
  },
  saved: [],
  logs: [],
};

function raw(result: object): string {
  return JSON.stringify([
    { path: "/w/a.http", fileName: "a.http", ranAt: 1, result },
  ]);
}

describe("sanitizeHistory traces tolerance", () => {
  it("keeps entries written before tracing existed", () => {
    const entries = sanitizeHistory(raw(baseResult));
    expect(entries).toHaveLength(1);
    expect(entries[0].result.traces).toBeUndefined();
  });

  it("accepts entries that carry traces", () => {
    const traces = [
      {
        phase: "onRequest",
        file: "a.interceptor.js",
        status: "ok",
        elapsed_ms: 3,
        summary: null,
      },
    ];
    const entries = sanitizeHistory(raw({ ...baseResult, traces }));
    expect(entries).toHaveLength(1);
    expect(entries[0].result.traces).toHaveLength(1);
  });

  it("drops entries whose traces field is not a list", () => {
    const entries = sanitizeHistory(raw({ ...baseResult, traces: "nope" }));
    expect(entries).toHaveLength(0);
  });
});
