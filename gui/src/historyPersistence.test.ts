// @vitest-environment jsdom

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const saveHistory = vi.fn<(contents: string) => Promise<void>>();

vi.mock("./api", () => ({
  api: { saveHistory: (contents: string) => saveHistory(contents) },
}));

import type { HistoryEntry, RunResult } from "./types";
import {
  flushHistory,
  persistHistory,
  resetHistoryPersistenceForTests,
} from "./store/slices/history";

function entry(index: number): HistoryEntry {
  const result = {
    selected_environment: null,
    request: {
      name: null,
      method: "GET",
      url: `http://x.test/${index}`,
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
      url: `http://x.test/${index}`,
      headers: [],
      body: [index],
      elapsed: { secs: 0, nanos: 5 },
    },
    saved: [],
    logs: [],
  } as unknown as RunResult;
  return {
    id: `entry-${index}`,
    path: "/w/a.http",
    fileName: "a.http",
    ranAt: index,
    result,
  };
}

beforeEach(() => {
  vi.useFakeTimers();
  saveHistory.mockReset();
  saveHistory.mockResolvedValue(undefined);
  resetHistoryPersistenceForTests();
});

afterEach(() => {
  resetHistoryPersistenceForTests();
  vi.useRealTimers();
});

describe("persistHistory debounce", () => {
  it("coalesces a burst of snapshots into one write", async () => {
    persistHistory([entry(1)]);
    persistHistory([entry(1), entry(2)]);
    persistHistory([entry(1), entry(2), entry(3)]);
    expect(saveHistory).not.toHaveBeenCalled();

    await vi.advanceTimersByTimeAsync(750);
    await Promise.resolve();
    expect(saveHistory).toHaveBeenCalledTimes(1);
    expect(saveHistory.mock.calls[0][0]).toContain('"version":2');
    expect(saveHistory.mock.calls[0][0]).toContain("entry-3");
  });

  it("flushes at the maximum wait when edits keep resetting the debounce", async () => {
    persistHistory([entry(1)]);
    for (let step = 1; step <= 6; step += 1) {
      await vi.advanceTimersByTimeAsync(500);
      persistHistory([entry(step)]);
    }
    // 3s of continuous activity: the max-wait deadline fires despite the
    // trailing debounce never going quiet.
    await vi.advanceTimersByTimeAsync(0);
    expect(saveHistory).toHaveBeenCalled();
  });

  it("writes a trailing snapshot when a run lands during an in-flight save", async () => {
    persistHistory([entry(1)]);
    await vi.advanceTimersByTimeAsync(750);
    await Promise.resolve();
    expect(saveHistory).toHaveBeenCalledTimes(1);

    persistHistory([entry(1), entry(2)]);
    await vi.advanceTimersByTimeAsync(750);
    await Promise.resolve();
    expect(saveHistory).toHaveBeenCalledTimes(2);
  });

  it("flushHistory writes a pending snapshot without waiting for the timer", async () => {
    persistHistory([entry(9)]);
    flushHistory();
    await Promise.resolve();
    expect(saveHistory).toHaveBeenCalledTimes(1);
  });
});
