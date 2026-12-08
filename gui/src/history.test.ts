import { describe, expect, it } from "vitest";
import {
  HISTORY_CAP,
  locateHistoryRequest,
  makeHistoryId,
  sanitizeHistory,
  sanitizeHistoryEntries,
  upsertHistory,
} from "./history";
import type { HttpRequest, RequestSummary, RunResult } from "./types";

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
  return JSON.stringify([{ path: "/w/a.http", fileName: "a.http", ranAt: 1, result }]);
}

/** Fully typed request fixture for the pure helpers. */
function request(patch: Partial<HttpRequest> = {}): HttpRequest {
  return {
    name: null,
    method: "GET",
    url: "http://x.test/",
    headers: [],
    body: null,
    line: 1,
    flags: { no_redirect: false, no_cookie_jar: false, no_auto_encoding: false },
    save_targets: [],
    extract: [],
    ...patch,
  };
}

function runResult(patch: Partial<HttpRequest> = {}): RunResult {
  return { ...baseResult, request: request(patch) };
}

function summary(patch: Partial<RequestSummary> = {}): RequestSummary {
  return { index: 0, name: null, method: "GET", url: "http://x.test/", line: 1, ...patch };
}

/** One legacy on-disk entry, carrying its (now stale) stored id. */
function legacyEntry(result: object, id: string, ranAt: number): object {
  return { path: "/w/a.http", fileName: "a.http", ranAt, result, id };
}

describe("makeHistoryId", () => {
  it("keys a named request on its name alone", () => {
    expect(makeHistoryId("/w/a.http", request({ name: "login" }))).toBe(
      JSON.stringify(["/w/a.http", "login"]),
    );
  });

  it("ignores method and URL edits for named requests", () => {
    const id = makeHistoryId("/w/a.http", request({ name: "login" }));
    expect(
      makeHistoryId("/w/a.http", request({ name: "login", method: "POST", url: "http://y.test/" })),
    ).toBe(id);
  });

  it("keys an unnamed request on method and URL", () => {
    const id = makeHistoryId("/w/a.http", request());
    expect(makeHistoryId("/w/a.http", request())).toBe(id);
    expect(makeHistoryId("/w/a.http", request({ url: "http://y.test/" }))).not.toBe(id);
    expect(makeHistoryId("/w/a.http", request({ method: "POST" }))).not.toBe(id);
  });

  it("treats an empty or non-string name as unnamed", () => {
    const unnamed = makeHistoryId("/w/a.http", request());
    expect(makeHistoryId("/w/a.http", request({ name: "" }))).toBe(unnamed);
    expect(makeHistoryId("/w/a.http", request({ name: 42 as unknown as string }))).toBe(unnamed);
  });

  it("never collides between the named and unnamed forms", () => {
    expect(makeHistoryId("/w/a.http", request({ name: "GET" }))).not.toBe(
      makeHistoryId("/w/a.http", request()),
    );
  });

  it("separates files", () => {
    expect(makeHistoryId("/w/b.http", request({ name: "login" }))).not.toBe(
      makeHistoryId("/w/a.http", request({ name: "login" })),
    );
  });
});

describe("upsertHistory", () => {
  it("refreshes the row of a named request across method and URL edits", () => {
    const first = upsertHistory([], "/w/a.http", "a.http", [runResult({ name: "login" })], 100);
    expect(first.next).toHaveLength(1);
    expect(first.selectedId).toBe(first.next[0].id);

    const rerun = upsertHistory(
      first.next,
      "/w/a.http",
      "a.http",
      [runResult({ name: "login", method: "POST", url: "http://y.test/" })],
      200,
    );
    expect(rerun.next).toHaveLength(1);
    expect(rerun.next[0].ranAt).toBe(200);
    expect(rerun.next[0].result.request.url).toBe("http://y.test/");
    expect(rerun.selectedId).toBe(rerun.next[0].id);
  });

  it("adds a row when an unnamed request's URL changes", () => {
    const first = upsertHistory([], "/w/a.http", "a.http", [runResult()], 100);
    const again = upsertHistory(
      first.next,
      "/w/a.http",
      "a.http",
      [runResult({ url: "http://y.test/" })],
      200,
    );
    expect(again.next).toHaveLength(2);
  });

  it("keeps one row per block across a mixed run_all batch", () => {
    const { next } = upsertHistory(
      [],
      "/w/a.http",
      "a.http",
      [
        runResult({ name: "one", url: "http://x.test/1" }),
        runResult({ name: "two", url: "http://x.test/2" }),
        runResult({ line: 9, url: "http://x.test/3" }),
        runResult({ line: 17, method: "POST", url: "http://x.test/4" }),
      ],
      100,
    );
    expect(next).toHaveLength(4);
  });

  it("collapses same-named batch results into the last run", () => {
    const { next, selectedId } = upsertHistory(
      [],
      "/w/a.http",
      "a.http",
      [
        runResult({ name: "dup", url: "http://x.test/1" }),
        runResult({ name: "dup", url: "http://x.test/2" }),
      ],
      100,
    );
    expect(next).toHaveLength(1);
    expect(next[0].result.request.url).toBe("http://x.test/2");
    expect(selectedId).toBe(next[0].id);
  });

  it("separates the same name in different files", () => {
    const first = upsertHistory([], "/w/a.http", "a.http", [runResult({ name: "login" })], 100);
    const both = upsertHistory(
      first.next,
      "/w/b.http",
      "b.http",
      [runResult({ name: "login" })],
      200,
    );
    expect(both.next).toHaveLength(2);
  });

  it("skips @no-log results and keeps the previous history", () => {
    const first = upsertHistory([], "/w/a.http", "a.http", [runResult({ name: "login" })], 100);
    const noLog = runResult({
      name: "secret",
      flags: { no_redirect: false, no_cookie_jar: false, no_auto_encoding: false, no_log: true },
    });
    const { next, selectedId } = upsertHistory(first.next, "/w/a.http", "a.http", [noLog], 200);
    expect(next).toEqual(first.next);
    expect(selectedId).toBe("");
  });

  it("records only the loggable half of a mixed batch", () => {
    const { next, selectedId } = upsertHistory(
      [],
      "/w/a.http",
      "a.http",
      [
        runResult({ name: "visible" }),
        runResult({
          name: "secret",
          flags: {
            no_redirect: false,
            no_cookie_jar: false,
            no_auto_encoding: false,
            no_log: true,
          },
        }),
      ],
      100,
    );
    expect(next).toHaveLength(1);
    expect(next[0].result.request.name).toBe("visible");
    expect(selectedId).toBe(next[0].id);
  });

  it("caps the list at HISTORY_CAP", () => {
    const results = Array.from({ length: HISTORY_CAP + 5 }, (_, i) => runResult({ name: `r${i}` }));
    const { next } = upsertHistory([], "/w/a.http", "a.http", results, 100);
    expect(next).toHaveLength(HISTORY_CAP);
  });
});

describe("sanitizeHistory under the name key", () => {
  it("re-keys legacy named rows and keeps only the newest per name", () => {
    // The same named block recorded twice (before and after an edit)
    // under the old method+URL ids, stored newest-first.
    const entries = sanitizeHistory(
      JSON.stringify([
        legacyEntry(
          runResult({ name: "login", method: "POST", url: "http://y.test/" }),
          JSON.stringify(["/w/a.http", "POST", "http://y.test/"]),
          200,
        ),
        legacyEntry(
          runResult({ name: "login" }),
          JSON.stringify(["/w/a.http", "GET", "http://x.test/"]),
          100,
        ),
      ]),
    );
    expect(entries).toHaveLength(1);
    expect(entries[0].ranAt).toBe(200);
    expect(entries[0].id).toBe(JSON.stringify(["/w/a.http", "login"]));
  });

  it("keeps legacy unnamed rows on their method+URL key", () => {
    const entries = sanitizeHistory(
      JSON.stringify([
        legacyEntry(baseResult, JSON.stringify(["/w/a.http", "GET", "http://x.test/"]), 1),
      ]),
    );
    expect(entries).toHaveLength(1);
    expect(entries[0].id).toBe(JSON.stringify(["/w/a.http", "GET", "http://x.test/"]));
  });

  it("treats a non-string name as unnamed", () => {
    const weird = { ...baseResult, request: { ...baseResult.request, name: 42 } };
    const entries = sanitizeHistory(JSON.stringify([legacyEntry(weird, "whatever", 1)]));
    expect(entries).toHaveLength(1);
    expect(entries[0].id).toBe(makeHistoryId("/w/a.http", baseResult.request));
  });
});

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

describe("locateHistoryRequest", () => {
  it("finds a named request by name, ignoring method and line", () => {
    const summaries = [
      summary({ index: 0, name: "other", line: 1 }),
      summary({ index: 1, name: "login", line: 3 }),
    ];
    expect(
      locateHistoryRequest(
        summaries,
        request({ name: "login", method: "POST", url: "http://moved/", line: 9 }),
      ),
    ).toBe(summaries[1]);
  });

  it("takes the first block for duplicate names", () => {
    const summaries = [
      summary({ index: 0, name: "dup", line: 1 }),
      summary({ index: 1, name: "dup", line: 5 }),
    ];
    expect(locateHistoryRequest(summaries, request({ name: "dup" }))).toBe(summaries[0]);
  });

  it("treats an empty name as unnamed", () => {
    const summaries = [summary({ index: 0 })];
    expect(locateHistoryRequest(summaries, request({ name: "" }))).toBe(summaries[0]);
  });

  it("finds an unnamed request by method and URL even after it moved", () => {
    const summaries = [summary({ index: 0, line: 5 })];
    expect(locateHistoryRequest(summaries, request({ line: 1, url: "http://x.test/" }))).toBe(
      summaries[0],
    );
  });

  it("falls back to the recorded line when the URL is templated", () => {
    const summaries = [summary({ index: 0, url: "{{host}}/x", line: 4 })];
    expect(
      locateHistoryRequest(summaries, request({ line: 4, method: "GET", url: "http://w.test/x" })),
    ).toBe(summaries[0]);
  });

  it("does not hit a moved line when the method changed", () => {
    const summaries = [summary({ index: 0, url: "{{host}}/x", method: "POST", line: 4 })];
    expect(
      locateHistoryRequest(summaries, request({ line: 4, method: "GET", url: "http://w.test/x" })),
    ).toBeUndefined();
  });

  it("returns undefined when nothing matches", () => {
    expect(locateHistoryRequest([], request())).toBeUndefined();
  });
});

describe("sanitizeHistory structural rejection", () => {
  const entry = (patch: Record<string, unknown> = {}) => ({
    path: "/w/a.http",
    fileName: "a.http",
    ranAt: 1,
    result: baseResult,
    ...patch,
  });

  it("returns [] for invalid JSON and non-array documents", () => {
    expect(sanitizeHistory("{nope")).toEqual([]);
    expect(sanitizeHistoryEntries(null)).toEqual([]);
    expect(sanitizeHistoryEntries({ items: [] })).toEqual([]);
    expect(sanitizeHistoryEntries("x")).toEqual([]);
  });

  it("drops entries with invalid envelope fields", () => {
    const bad = [
      null,
      3,
      "x",
      entry({ path: "" }),
      entry({ path: 5 }),
      entry({ fileName: "" }),
      entry({ fileName: null }),
      entry({ ranAt: "1" }),
      entry({ ranAt: Number.POSITIVE_INFINITY }),
      entry({ result: null }),
    ];
    expect(sanitizeHistoryEntries(bad)).toEqual([]);
    expect(sanitizeHistoryEntries([entry(), ...bad])).toHaveLength(1);
  });

  it("rejects malformed RunResult trees", () => {
    const broken = [
      { request: null },
      { request: "x" },
      { response: null },
      { request: { ...baseResult.request, method: 5 } },
      { request: { ...baseResult.request, url: 5 } },
      { request: { ...baseResult.request, headers: "x" } },
      { response: { ...baseResult.response, status: "200" } },
      { response: { ...baseResult.response, headers: "x" } },
      { response: { ...baseResult.response, body: "x" } },
      { response: { ...baseResult.response, elapsed: null } },
      { saved: "x" },
      { logs: null },
    ];
    for (const patch of broken) {
      expect(
        sanitizeHistoryEntries([entry({ result: { ...baseResult, ...patch } })]),
        JSON.stringify(patch),
      ).toEqual([]);
    }
  });
});
