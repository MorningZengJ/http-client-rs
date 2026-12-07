import { describe, expect, it } from "vitest";
import type { RunResult, ScriptTrace } from "./types";
import {
  appendConsoleEntry,
  consoleRunsFromResults,
  hasConsoleOutput,
  MAX_CONSOLE_ENTRIES,
  type ScriptConsoleEntry,
} from "./consolePayload";

/** Minimal RunResult stub: the builder only reads these fields. */
function result(patch: {
  name?: string | null;
  method?: string;
  url?: string;
  status?: number;
  logs?: RunResult["logs"];
  traces?: ScriptTrace[];
  tests?: RunResult["tests"];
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
    ...(patch.tests === undefined ? {} : { tests: patch.tests }),
  } as RunResult;
}

describe("consoleRunsFromResults", () => {
  it("labels runs by request name, falling back to method + url", () => {
    const runs = consoleRunsFromResults([
      result({ name: "登录" }),
      result({ method: "POST", url: "http://target.test/login" }),
    ]);
    expect(runs.map((run) => run.label)).toEqual(["登录", "POST http://target.test/login"]);
  });

  it("carries the status, logs and per-run traces", () => {
    const logs = [{ level: "log", message: "hi", file: null, phase: null }];
    const traces: ScriptTrace[] = [
      { phase: "onRequest", file: null, status: "ok", elapsed_ms: 1, summary: null },
    ];
    const runs = consoleRunsFromResults([result({ status: 404, logs, traces })]);
    expect(runs).toHaveLength(1);
    expect(runs[0].status).toBe(404);
    expect(runs[0].logs).toBe(logs);
    expect(runs[0].traces).toBe(traces);
  });

  it("defaults traces to an empty list for untraced results", () => {
    const runs = consoleRunsFromResults([result({})]);
    expect(runs[0].traces).toEqual([]);
    expect(runs[0].tests).toEqual([]);
  });

  it("carries client.test results", () => {
    const tests = [
      { name: "status", passed: true },
      { name: "body", passed: false, message: "expected 200" },
    ];
    const runs = consoleRunsFromResults([result({ tests })]);
    expect(runs[0].tests).toEqual(tests);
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
          result({
            traces: [
              { phase: "load", file: null, status: "ok", elapsed_ms: 0, summary: null },
            ] as ScriptTrace[],
          }),
        ]),
      ),
    ).toBe(true);
    expect(
      hasConsoleOutput(consoleRunsFromResults([result({ tests: [{ name: "ok", passed: true }] })])),
    ).toBe(true);
  });
});

/** Minimal console entry: appendConsoleEntry only needs the identity. */
function entry(ranAt: number): ScriptConsoleEntry {
  return {
    title: `run-${ranAt}`,
    ranAt,
    logs: [],
    traces: [],
    error: null,
    durationMs: null,
  };
}

describe("appendConsoleEntry", () => {
  it("appends entries in run order (newest last)", () => {
    const first = entry(1);
    const second = entry(2);
    expect(appendConsoleEntry([first], second)).toEqual([first, second]);
  });

  it("does not mutate the input array", () => {
    const current = [entry(1)];
    const snapshot = [...current];
    const next = appendConsoleEntry(current, entry(2));
    expect(current).toEqual(snapshot);
    expect(next).not.toBe(current);
  });

  it("trims the oldest entries once the cap is exceeded", () => {
    const full = Array.from({ length: MAX_CONSOLE_ENTRIES }, (_, i) => entry(i));
    const newest = entry(MAX_CONSOLE_ENTRIES);
    const next = appendConsoleEntry(full, newest);
    expect(next).toHaveLength(MAX_CONSOLE_ENTRIES);
    expect(next[0]).toBe(full[1]);
    expect(next[next.length - 1]).toBe(newest);
  });

  it("keeps the list unchanged in order when exactly at the cap", () => {
    const full = Array.from({ length: MAX_CONSOLE_ENTRIES }, (_, i) => entry(i));
    expect(appendConsoleEntry(full, entry(-1))).toHaveLength(MAX_CONSOLE_ENTRIES);
  });
});
