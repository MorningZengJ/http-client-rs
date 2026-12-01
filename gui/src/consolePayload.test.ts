import { describe, expect, it } from "vitest";
import type { RunResult, ScriptTrace } from "./types";
import { consoleRunsFromResults, hasConsoleOutput } from "./consolePayload";

/** Minimal RunResult stub: the builder only reads these fields. */
function result(patch: {
  name?: string | null;
  method?: string;
  url?: string;
  status?: number;
  logs?: RunResult["logs"];
  traces?: ScriptTrace[];
}): RunResult {
  return {
    selected_environment: null,
    request: {
      name: patch.name ?? null,
      method: patch.method ?? "GET",
      url: patch.url ?? "http://target.test/",
      headers: [],
      body: null,
      line: 1,
      flags: {
        no_redirect: false,
        no_cookie_jar: false,
        no_auto_encoding: false,
      },
      save_targets: [],
      extract: [],
    },
    response: {
      status: patch.status ?? 200,
      reason: "OK",
      url: patch.url ?? "http://target.test/",
      headers: [],
      body: [],
      elapsed: { secs: 0, nanos: 0 },
    },
    saved: [],
    logs: patch.logs ?? [],
    ...(patch.traces === undefined ? {} : { traces: patch.traces }),
  } as RunResult;
}

describe("consoleRunsFromResults", () => {
  it("labels runs by request name, falling back to method + url", () => {
    const runs = consoleRunsFromResults([
      result({ name: "登录" }),
      result({ method: "POST", url: "http://target.test/login" }),
    ]);
    expect(runs.map((run) => run.label)).toEqual([
      "登录",
      "POST http://target.test/login",
    ]);
  });

  it("carries the status, logs and per-run traces", () => {
    const logs = [{ level: "log", message: "hi", file: null, phase: null }];
    const traces: ScriptTrace[] = [
      { phase: "onRequest", file: null, status: "ok", elapsed_ms: 1, summary: null },
    ];
    const runs = consoleRunsFromResults([
      result({ status: 404, logs, traces }),
    ]);
    expect(runs).toHaveLength(1);
    expect(runs[0].status).toBe(404);
    expect(runs[0].logs).toBe(logs);
    expect(runs[0].traces).toBe(traces);
  });

  it("defaults traces to an empty list for untraced results", () => {
    const runs = consoleRunsFromResults([result({})]);
    expect(runs[0].traces).toEqual([]);
  });
});

describe("hasConsoleOutput", () => {
  it("is false for a log-free batch", () => {
    expect(hasConsoleOutput(consoleRunsFromResults([result({})]))).toBe(false);
  });

  it("is true when any run has logs or traces", () => {
    expect(
      hasConsoleOutput(
        consoleRunsFromResults([
          result({}),
          result({ logs: [{ level: "warn", message: "!", file: null, phase: null }] }),
        ]),
      ),
    ).toBe(true);
    expect(
      hasConsoleOutput(
        consoleRunsFromResults([
          result({ traces: [
            { phase: "load", file: null, status: "ok", elapsed_ms: 0, summary: null },
          ] as ScriptTrace[] }),
        ]),
      ),
    ).toBe(true);
  });
});
