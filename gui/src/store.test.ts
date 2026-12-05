// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { OpenTab } from "./store/types";
import type { RunResult, SaveOutcome } from "./types";

const { apiMock } = vi.hoisted(() => ({
  apiMock: {
    openFile: vi.fn(),
    saveFile: vi.fn(),
    readFile: vi.fn(),
    listRequests: vi.fn(),
    diagnostics: vi.fn(),
    run: vi.fn(),
    runScript: vi.fn(),
    indexResponseRefs: vi.fn(),
    createFile: vi.fn(),
    scanWorkspace: vi.fn(),
    listWorkspaceDirs: vi.fn(),
    watchWorkspace: vi.fn(),
    deletePaths: vi.fn(),
    undoDelete: vi.fn(),
    redoDelete: vi.fn(),
    getSettings: vi.fn(),
    systemLocale: vi.fn(),
    effectiveProxy: vi.fn(),
    saveSettings: vi.fn(),
    clearScriptCache: vi.fn(),
    loadHistory: vi.fn(),
    saveHistory: vi.fn(),
    testConnection: vi.fn(),
    jumpVariable: vi.fn(),
    jumpFileReference: vi.fn(),
    pickFile: vi.fn(),
    pickDirectory: vi.fn(),
    pickWorkspaceRoot: vi.fn(),
    removeWorkspaceRoot: vi.fn(),
    migrateWorkspaceRoots: vi.fn(),
    requestsInFile: vi.fn(),
    completions: vi.fn(),
    resolveRequest: vi.fn(),
    previewInheritedHeaders: vi.fn(),
  },
}));

vi.mock("./api", () => ({ api: apiMock, ApiError: class ApiError extends Error {} }));
vi.mock("./editor/setup", () => ({
  monaco: { editor: { getModel: () => null }, Uri: { parse: (path: string) => path } },
}));
vi.mock("./editor/httpThemeRuntime", () => ({ applyHttpTheme: vi.fn() }));
vi.mock("./skins", () => ({ applySkin: vi.fn() }));
vi.mock("./workspaceBridge", () => ({
  workspaceBridge: { addTab: vi.fn(), selectTab: vi.fn(), closeTab: vi.fn() },
}));
vi.mock("@tauri-apps/api/core", () => ({ isTauri: () => false }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ message: vi.fn(), ask: vi.fn() }));

const ROOT = "C:\\ws";
const HTTP = `${ROOT}\\a.http`;

function makeTab(overrides: Partial<OpenTab> = {}): OpenTab {
  return {
    path: HTTP,
    fileName: "a.http",
    kind: "http",
    content: "",
    dirty: false,
    mergeBase: "",
    lastDiskContent: "",
    requests: [],
    selectedIndex: null,
    environments: [],
    activeEnv: null,
    diagnostics: [],
    inheritedHeaders: [],
    results: [],
    ...overrides,
  };
}

function makeResult(): RunResult {
  return {
    selected_environment: null,
    request: {
      name: "probe",
      method: "GET",
      url: "http://127.0.0.1/probe",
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
      url: "http://127.0.0.1/probe",
      headers: [],
      body: [],
      elapsed: { secs: 0, nanos: 0 },
    },
    saved: [],
    logs: [],
  };
}

/** Import a fresh store instance (fresh runtime singletons) per test. */
async function loadStore() {
  vi.resetModules();
  const store = await import("./store");
  const { runtime } = await import("./store/runtime");
  apiMock.listRequests.mockResolvedValue([]);
  apiMock.diagnostics.mockResolvedValue([]);
  apiMock.previewInheritedHeaders.mockResolvedValue({ blocks: [], warning: null });
  apiMock.scanWorkspace.mockResolvedValue([]);
  return { store, runtime };
}

beforeEach(() => {
  // Timer-hermetic tests: every store instance schedules debounced work
  // (refresh, idle save, header/env previews) on module-level timers. With
  // real timers a debounce left by one test can fire during another and hit
  // the shared apiMock, so tests run on a fake clock and never advance it
  // unless they mean to.
  vi.useFakeTimers();
  localStorage.clear();
  for (const fn of Object.values(apiMock)) fn.mockReset();
});

afterEach(() => {
  vi.useRealTimers();
});

describe("run guard wiring", () => {
  it("does not call the backend when simulated offline", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ tabs: [makeTab()], activePath: HTTP, offline: true });

    await s.getState().runAll();

    expect(apiMock.run).not.toHaveBeenCalled();
    expect(s.getState().running).toBe(false);
  });

  it("does not call the backend while another run is in flight", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ tabs: [makeTab()], activePath: HTTP, running: true });

    await s.getState().runAll();

    expect(apiMock.run).not.toHaveBeenCalled();
  });

  it("does not call the backend without an active .http tab", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ tabs: [], activePath: null });

    await s.getState().runAll();

    expect(apiMock.run).not.toHaveBeenCalled();
  });

  it("runs the active tab and records the batch in history", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ tabs: [makeTab()], activePath: HTTP });
    apiMock.run.mockResolvedValue({
      results: [makeResult()],
      error: null,
      pending_logs: [],
      pending_traces: [],
    });

    await s.getState().runAll();

    expect(apiMock.run).toHaveBeenCalledTimes(1);
    expect(apiMock.run.mock.calls[0][0]).toMatchObject({ path: HTTP, all: true });
    expect(s.getState().running).toBe(false);
    expect(s.getState().history).toHaveLength(1);
    expect(s.getState().tabs[0].results).toHaveLength(1);
  });
});

describe("save and conflict ordering", () => {
  it("serializes two saves of the same path", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({
      tabs: [makeTab({ dirty: true, content: "new", lastDiskContent: "old" })],
      activePath: HTTP,
    });

    let rejectFirst!: (error: Error) => void;
    apiMock.saveFile
      .mockReturnValueOnce(new Promise<SaveOutcome>((_, reject) => (rejectFirst = reject)))
      .mockResolvedValue({ status: "saved" });

    const first = s.getState().save();
    const second = s.getState().save();
    await Promise.resolve();

    expect(apiMock.saveFile).toHaveBeenCalledTimes(1);
    // A failed write leaves the tab dirty, so the queued save runs next.
    rejectFirst(new Error("disk busy"));
    await first;
    await second;
    expect(apiMock.saveFile).toHaveBeenCalledTimes(2);
  });

  it("queues a conflict and blocks further saves until it is resolved", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({
      tabs: [makeTab({ dirty: true, content: "new", lastDiskContent: "old" })],
      activePath: HTTP,
    });
    apiMock.saveFile.mockResolvedValue({ status: "conflict", disk_content: "disk" });

    await s.getState().save();

    expect(s.getState().conflicts).toHaveLength(1);
    expect(s.getState().conflicts[0]).toMatchObject({
      path: HTTP,
      diskContent: "disk",
      bufferContent: "new",
    });

    expect(await s.getState().saveAllDirty()).toBe(false);
    expect(apiMock.saveFile).toHaveBeenCalledTimes(1);
  });
});

describe("workspace delete, undo, and redo", () => {
  it("closes affected tabs and clears conflicts after a delete", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({
      tabs: [makeTab()],
      activePath: HTTP,
      workspaceRoots: [ROOT],
      conflicts: [
        {
          path: HTTP,
          fileName: "a.http",
          diskContent: "disk",
          bufferContent: "buffer",
          baseContent: "",
          merged: null,
          mergeUnavailable: true,
        },
      ],
    });
    apiMock.deletePaths.mockResolvedValue({
      deleted: [{ path: HTTP, is_dir: false, undo_available: true }],
      failed: [],
      removed_roots: [],
      can_undo: true,
      can_redo: false,
    });

    const outcome = await s.getState().deleteWorkspacePaths([HTTP]);

    expect(outcome.deleted).toHaveLength(1);
    expect(s.getState().tabs).toHaveLength(0);
    expect(s.getState().conflicts).toHaveLength(0);
    expect(apiMock.scanWorkspace).toHaveBeenCalled();
  });

  it("restores roots when the backend reports a restored root", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ workspaceRoots: [] });
    apiMock.undoDelete.mockResolvedValue({
      restored: [HTTP],
      failed: [],
      restored_roots: [ROOT],
      can_undo: false,
      can_redo: true,
    });

    await s.getState().undoWorkspaceDelete();

    expect(s.getState().workspaceRoots).toEqual([ROOT]);
  });

  it("refuses to redo while an affected tab has unsaved edits", async () => {
    const { store, runtime } = await loadStore();
    const s = store.useStore;
    runtime.lastUndoRestored = [ROOT];
    s.setState({ tabs: [makeTab({ dirty: true })], activePath: HTTP });

    expect(await s.getState().redoWorkspaceDelete()).toBeNull();
    expect(apiMock.redoDelete).not.toHaveBeenCalled();
  });
});

describe("environment selection", () => {
  it("updates the tab and remembers the choice per file", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ tabs: [makeTab({ environments: ["dev", "prod"] })], activePath: HTTP });

    s.getState().setActiveEnv("dev", HTTP);

    expect(s.getState().tabs[0].activeEnv).toBe("dev");
    const stored = JSON.parse(localStorage.getItem("httpc.activeEnvByFile") ?? "{}");
    expect(stored[HTTP]).toBe("dev");
  });
});

describe("inherited header previews", () => {
  it("refreshes the preview after a content edit", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    const blocks = [
      {
        line: 2,
        header_end_line: 2,
        headers: [
          {
            name: "X-Client",
            value: "httpc",
            force_override: false,
            file: `${ROOT}\\.headers.yml`,
            line: 1,
            column: 12,
          },
        ],
      },
    ];
    apiMock.previewInheritedHeaders.mockResolvedValue({ blocks, warning: null });
    s.setState({ tabs: [makeTab()], activePath: HTTP });

    s.getState().setContentAt(HTTP, "### a\nGET http://x/\n");
    await vi.advanceTimersByTimeAsync(300);

    expect(apiMock.previewInheritedHeaders).toHaveBeenCalledWith(
      HTTP,
      "### a\nGET http://x/\n",
      null,
    );
    expect(s.getState().tabs[0].inheritedHeaders).toEqual(blocks);
  });

  it("refreshes every open .http tab when a .headers file changes", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    const other = `${ROOT}\\b.http`;
    s.setState({
      tabs: [makeTab(), makeTab({ path: other, fileName: "b.http" })],
      activePath: HTTP,
    });

    s.getState().handleFileChanges([`${ROOT}\\.headers.yml`]);
    await vi.advanceTimersByTimeAsync(300);

    expect(apiMock.previewInheritedHeaders).toHaveBeenCalledTimes(2);
    expect(apiMock.previewInheritedHeaders).toHaveBeenCalledWith(HTTP, "", null);
    expect(apiMock.previewInheritedHeaders).toHaveBeenCalledWith(other, "", null);
  });
});
