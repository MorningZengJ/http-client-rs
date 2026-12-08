import { beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/core", () => ({ isTauri: () => true }));

import { installResponseRefIndexSubscription } from "./subscriptions";
import type { AppState } from "../types";

interface FakeStore {
  getState(): AppState;
  setState(patch: Partial<AppState>): void;
  subscribe(fn: (state: AppState, prev: AppState) => void): () => void;
}

function harness() {
  const refreshResponseRefIndex = vi.fn(async () => {});
  let state = {
    activePath: null,
    workspaceRoots: [],
    settings: null,
    tabs: [],
    responseRefIndex: { stale: true },
    refreshResponseRefIndex,
  } as unknown as AppState;
  const listeners: ((state: AppState, prev: AppState) => void)[] = [];
  const store: FakeStore = {
    getState: () => state,
    setState: (patch) => {
      state = { ...state, ...patch } as AppState;
    },
    subscribe: (fn) => {
      listeners.push(fn);
      return () => {};
    },
  };
  const emit = (patch: Partial<AppState>) => {
    const prev = state;
    state = { ...state, ...patch } as AppState;
    for (const listener of listeners) listener(state, prev);
  };
  installResponseRefIndexSubscription(store as never);
  return { emit, refreshResponseRefIndex, store };
}

function httpTab(content: string): any {
  return {
    path: "C:/ws/a.http",
    fileName: "a.http",
    kind: "http",
    content,
    dirty: false,
    mergeBase: content,
    lastDiskContent: content,
    requests: [],
    selectedIndex: null,
    environments: [],
    activeEnv: null,
    diagnostics: [],
    inheritedHeaders: [],
    results: [],
  };
}

function settingsWithOutputDir(dir: string): any {
  return {
    response_output: { enabled: true, dir, rules: [] },
  };
}

beforeEach(() => {
  vi.useFakeTimers();
});

describe("response reference index subscription", () => {
  it("clears the index and refreshes when the active http path changes", () => {
    const { emit, refreshResponseRefIndex, store } = harness();
    const tab = httpTab("GET http://x/\n");
    emit({ tabs: [tab], activePath: "C:/ws/a.http" });

    expect(store.getState().responseRefIndex).toEqual({});
    expect(refreshResponseRefIndex).toHaveBeenCalledTimes(1);
  });

  it("does not refresh for a non-http tab", () => {
    const { emit, refreshResponseRefIndex, store } = harness();
    const tab = { ...httpTab(""), kind: "env" } as never;
    emit({ tabs: [tab], activePath: "C:/ws/a.http" });

    expect(store.getState().responseRefIndex).toEqual({});
    expect(refreshResponseRefIndex).not.toHaveBeenCalled();
  });

  it("refreshes after a debounce when a <> reference appears", async () => {
    const { emit, refreshResponseRefIndex } = harness();
    const tab = httpTab("GET http://x/\n");
    emit({ tabs: [tab], activePath: "C:/ws/a.http" });
    refreshResponseRefIndex.mockClear();

    const next = httpTab("GET http://x/\n<> a.json\n");
    emit({ tabs: [next] });
    expect(refreshResponseRefIndex).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(260);
    expect(refreshResponseRefIndex).toHaveBeenCalledTimes(1);
  });

  it("ignores ordinary edits without response references", async () => {
    const { emit, refreshResponseRefIndex } = harness();
    const tab = httpTab("GET http://x/\n");
    emit({ tabs: [tab], activePath: "C:/ws/a.http" });
    refreshResponseRefIndex.mockClear();

    emit({ tabs: [httpTab("GET http://x/\nX-Own: 1\n")] });
    await vi.advanceTimersByTimeAsync(300);
    expect(refreshResponseRefIndex).not.toHaveBeenCalled();
  });

  it("refreshes when workspace roots change", async () => {
    const { emit, refreshResponseRefIndex } = harness();
    const tab = httpTab("GET http://x/\n");
    emit({ tabs: [tab], activePath: "C:/ws/a.http" });
    refreshResponseRefIndex.mockClear();

    emit({ workspaceRoots: ["C:/other"] });
    await vi.advanceTimersByTimeAsync(260);
    expect(refreshResponseRefIndex).toHaveBeenCalledTimes(1);
  });

  it("refreshes when the output settings change", async () => {
    const { emit, refreshResponseRefIndex } = harness();
    const tab = httpTab("GET http://x/\n");
    emit({ tabs: [tab], activePath: "C:/ws/a.http", settings: settingsWithOutputDir("") });
    refreshResponseRefIndex.mockClear();

    emit({ settings: settingsWithOutputDir("C:/out") });
    await vi.advanceTimersByTimeAsync(260);
    expect(refreshResponseRefIndex).toHaveBeenCalledTimes(1);
  });

  it("does not schedule work for unrelated state updates", async () => {
    const { emit, refreshResponseRefIndex } = harness();
    const tab = httpTab("GET http://x/\n");
    emit({ tabs: [tab], activePath: "C:/ws/a.http" });
    refreshResponseRefIndex.mockClear();

    emit({ selectedHistoryId: "h1" } as never);
    await vi.advanceTimersByTimeAsync(300);
    expect(refreshResponseRefIndex).not.toHaveBeenCalled();
  });
});
