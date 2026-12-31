// @vitest-environment jsdom
import { message, ask } from "@tauri-apps/plugin-dialog";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { OpenTab } from "./store/types";
import type { HistoryEntry, RunResult, SaveOutcome } from "./types";

const { apiMock, tauriState } = vi.hoisted(() => ({
  tauriState: { tauri: false },
  apiMock: {
    openFile: vi.fn(),
    saveFile: vi.fn(),
    readFile: vi.fn(),
    listRequests: vi.fn(),
    diagnostics: vi.fn(),
    analyzeBuffer: vi.fn(),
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
  workspaceBridge: {
    addTab: vi.fn(),
    addSettingsTab: vi.fn(),
    selectTab: vi.fn(),
    closeTab: vi.fn(),
  },
}));
vi.mock("@tauri-apps/api/core", () => ({ isTauri: () => tauriState.tauri }));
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

function openedFile(path: string, requests: unknown[] = []) {
  return {
    path,
    content: "### a\nGET http://x/\n",
    requests,
    environments: [],
    active_environment: null,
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
  apiMock.analyzeBuffer.mockImplementation(
    async (path: string, content: string, env: string | null) => ({
      requests: await apiMock.listRequests(path, content),
      diagnostics: await apiMock.diagnostics(path, content, env),
      inherited_headers: await apiMock.previewInheritedHeaders(path, content, env),
    }),
  );
  apiMock.scanWorkspace.mockResolvedValue([]);
  return { store, runtime };
}

/** Notifications raised by the store instance loaded last. */
async function notifyEntries() {
  const { useNotifications } = await import("./notifications");
  return useNotifications.getState().entries;
}

beforeEach(() => {
  // Timer-hermetic tests: every store instance schedules debounced work
  // (refresh, idle save, header/env previews) on module-level timers. With
  // real timers a debounce left by one test can fire during another and hit
  // the shared apiMock, so tests run on a fake clock and never advance it
  // unless they mean to.
  vi.useFakeTimers();
  localStorage.clear();
  tauriState.tauri = false;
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

describe("exchange panel reveal on run", () => {
  async function hideExchange() {
    const { useLayout } = await import("./layout");
    const layout = useLayout.getState();
    useLayout.setState({
      visible: { ...layout.visible, response: false },
      respCollapsed: true,
    });
    return useLayout;
  }

  it("reveals a hidden Exchange window and expands a collapsed Response section", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    const useLayout = await hideExchange();
    s.setState({ tabs: [makeTab()], activePath: HTTP });
    apiMock.run.mockResolvedValue({
      results: [makeResult()],
      error: null,
      pending_logs: [],
      pending_traces: [],
    });

    await s.getState().runAll();

    expect(useLayout.getState().visible.response).toBe(true);
    expect(useLayout.getState().respCollapsed).toBe(false);
  });

  it("reveals the Exchange window even when the run fails", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    const useLayout = await hideExchange();
    s.setState({ tabs: [makeTab()], activePath: HTTP });
    apiMock.run.mockResolvedValue({
      results: [],
      error: { kind: "other", message: "boom", stack: [] },
      pending_logs: [],
      pending_traces: [],
    });

    await s.getState().runAll();

    expect(useLayout.getState().visible.response).toBe(true);
  });

  it("does not reveal the Exchange window when the run guard rejects", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    const useLayout = await hideExchange();
    s.setState({ tabs: [makeTab()], activePath: HTTP, offline: true });

    await s.getState().runAll();

    expect(useLayout.getState().visible.response).toBe(false);
    expect(useLayout.getState().respCollapsed).toBe(true);
  });

  it("does not reveal the Exchange window when the pre-run save conflicts", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    const useLayout = await hideExchange();
    s.setState({
      tabs: [makeTab({ dirty: true, content: "new", lastDiskContent: "old" })],
      activePath: HTTP,
    });
    apiMock.saveFile.mockResolvedValue({ status: "conflict", disk_content: "disk" });

    await s.getState().runAll();

    expect(apiMock.run).not.toHaveBeenCalled();
    expect(useLayout.getState().visible.response).toBe(false);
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

  it("keeps unaffected tabs and waits for an in-flight save before deleting", async () => {
    const { store, runtime } = await loadStore();
    const s = store.useStore;
    const other = `${ROOT}\\b.http`;
    s.setState({
      tabs: [makeTab(), makeTab({ path: other, fileName: "b.http" })],
      activePath: HTTP,
      workspaceRoots: [ROOT],
    });
    runtime.inFlightSaves.set(HTTP, Promise.resolve("saved" as const));
    apiMock.deletePaths.mockResolvedValue({
      deleted: [{ path: HTTP, is_dir: false, undo_available: true }],
      failed: [],
      removed_roots: [],
      can_undo: true,
      can_redo: false,
    });

    await s.getState().deleteWorkspacePaths([HTTP]);

    expect(s.getState().tabs.map((tab) => tab.path)).toEqual([other]);
    expect(s.getState().activePath).toBe(other);
  });

  it("drops a workspace root removed by the deletion", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ tabs: [], activePath: null, workspaceRoots: [ROOT] });
    apiMock.deletePaths.mockResolvedValue({
      deleted: [{ path: `${ROOT}\\gone.http`, is_dir: false, undo_available: true }],
      failed: [],
      removed_roots: [ROOT],
      can_undo: true,
      can_redo: false,
    });

    await s.getState().deleteWorkspacePaths([`${ROOT}\\gone.http`]);

    expect(s.getState().workspaceRoots).toEqual([]);
  });

  it("reports a failed delete and restores idle saves", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({
      tabs: [makeTab({ dirty: true, content: "x", lastDiskContent: "x" })],
      activePath: HTTP,
      workspaceRoots: [ROOT],
      settings: { auto_save_idle_secs: 1 } as never,
    });
    apiMock.deletePaths.mockResolvedValue({
      deleted: [],
      failed: [{ path: HTTP, error: "locked" }],
      removed_roots: [],
      can_undo: false,
      can_redo: false,
    });
    apiMock.saveFile.mockResolvedValue({ status: "saved" });

    const outcome = await s.getState().deleteWorkspacePaths([HTTP]);

    expect(outcome.failed).toHaveLength(1);
    const notices = await notifyEntries();
    expect(notices.some((entry) => entry.detail?.includes("locked"))).toBe(true);

    await vi.advanceTimersByTimeAsync(1_000);
    expect(apiMock.saveFile).toHaveBeenCalledWith(HTTP, "x", "x");
  });

  it("reports both the moved and the failed entries of a partial delete", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ tabs: [makeTab()], activePath: HTTP, workspaceRoots: [ROOT] });
    apiMock.deletePaths.mockResolvedValue({
      deleted: [{ path: HTTP, is_dir: false, undo_available: false }],
      failed: [{ path: `${ROOT}\\locked.http`, error: "in use" }],
      removed_roots: [],
      can_undo: true,
      can_redo: false,
    });

    const outcome = await s.getState().deleteWorkspacePaths([HTTP, `${ROOT}\\locked.http`]);

    expect(outcome.deleted).toHaveLength(1);
    expect(outcome.failed).toHaveLength(1);
    expect(s.getState().tabs).toHaveLength(0);
    const notices = await notifyEntries();
    expect(notices.some((entry) => entry.detail?.includes("in use"))).toBe(true);
    expect(notices.some((entry) => entry.level === "success")).toBe(true);
  });

  it("rejects an empty delete and surfaces backend delete failures", async () => {
    const { store } = await loadStore();
    const s = store.useStore;

    await expect(s.getState().deleteWorkspacePaths([])).rejects.toThrow();

    apiMock.deletePaths.mockRejectedValue(new Error("ipc fail"));
    await expect(s.getState().deleteWorkspacePaths([HTTP])).rejects.toThrow("ipc fail");
  });

  it("returns null for a no-op undo and warns about failed restores", async () => {
    const { store } = await loadStore();
    const s = store.useStore;

    apiMock.undoDelete.mockResolvedValue(null);
    expect(await s.getState().undoWorkspaceDelete()).toBeNull();

    apiMock.undoDelete.mockResolvedValue({
      restored: [],
      failed: [{ path: HTTP, error: "locked" }],
      restored_roots: [],
      can_undo: false,
      can_redo: true,
    });
    const outcome = await s.getState().undoWorkspaceDelete();
    expect(outcome!.failed).toHaveLength(1);
    const notices = await notifyEntries();
    expect(notices.some((entry) => entry.detail?.includes("locked"))).toBe(true);
  });

  it("reports undo backend failures", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    apiMock.undoDelete.mockRejectedValue(new Error("undo down"));

    expect(await s.getState().undoWorkspaceDelete()).toBeNull();
    const notices = await notifyEntries();
    expect(notices.some((entry) => entry.detail?.includes("undo down"))).toBe(true);
  });

  it("redoes into a closed tab and drops removed roots", async () => {
    const { store, runtime } = await loadStore();
    const s = store.useStore;
    runtime.lastUndoRestored = [HTTP];
    s.setState({ tabs: [makeTab()], activePath: HTTP, workspaceRoots: [ROOT] });
    apiMock.redoDelete.mockResolvedValue({
      deleted: [{ path: HTTP, is_dir: false, undo_available: true }],
      failed: [],
      removed_roots: [ROOT],
      can_undo: true,
      can_redo: false,
    });

    const outcome = await s.getState().redoWorkspaceDelete();

    expect(outcome!.deleted).toHaveLength(1);
    expect(s.getState().tabs).toHaveLength(0);
    expect(s.getState().workspaceRoots).toEqual([]);
    expect(runtime.lastUndoRestored).toEqual([]);
  });

  it("returns null for a no-op redo and reports failed redoes", async () => {
    const { store, runtime } = await loadStore();
    const s = store.useStore;
    runtime.lastUndoRestored = [HTTP];

    apiMock.redoDelete.mockResolvedValue(null);
    expect(await s.getState().redoWorkspaceDelete()).toBeNull();

    apiMock.redoDelete.mockResolvedValue({
      deleted: [],
      failed: [{ path: HTTP, error: "locked" }],
      removed_roots: [],
      can_undo: true,
      can_redo: false,
    });
    const outcome = await s.getState().redoWorkspaceDelete();
    expect(outcome!.failed).toHaveLength(1);
    const notices = await notifyEntries();
    expect(notices.some((entry) => entry.detail?.includes("locked"))).toBe(true);
  });

  it("reports redo backend failures", async () => {
    const { store, runtime } = await loadStore();
    const s = store.useStore;
    runtime.lastUndoRestored = [HTTP];
    apiMock.redoDelete.mockRejectedValue(new Error("redo down"));

    expect(await s.getState().redoWorkspaceDelete()).toBeNull();
    const notices = await notifyEntries();
    expect(notices.some((entry) => entry.detail?.includes("redo down"))).toBe(true);
  });
});

describe("response reference index", () => {
  const OTHER = `${ROOT}\\b.http`;

  it("clears the index without Tauri or an http tab", async () => {
    const { store } = await loadStore();
    const s = store.useStore;

    s.setState({ tabs: [makeTab()], activePath: HTTP });
    await s.getState().refreshResponseRefIndex();
    expect(apiMock.indexResponseRefs).not.toHaveBeenCalled();
    expect(s.getState().responseRefIndex).toEqual({});

    tauriState.tauri = true;
    s.setState({
      tabs: [makeTab({ kind: "file", fileName: "b.json", path: OTHER })],
      activePath: OTHER,
    });
    await s.getState().refreshResponseRefIndex();
    expect(s.getState().responseRefIndex).toEqual({});
  });

  it("indexes the active http tab and drops a superseded response", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ tabs: [makeTab({ content: "<> a.json\n" })], activePath: HTTP });
    tauriState.tauri = true;

    let release: ((value: Record<string, string>) => void) | null = null;
    apiMock.indexResponseRefs.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          release = resolve;
        }),
    );
    const first = s.getState().refreshResponseRefIndex();
    apiMock.indexResponseRefs.mockResolvedValueOnce({ "b.json": "C:/out/b.json" });
    await s.getState().refreshResponseRefIndex();
    expect(s.getState().responseRefIndex).toEqual({ "b.json": "C:/out/b.json" });

    release!({ "a.json": "C:/out/a.json" });
    await first;
    expect(s.getState().responseRefIndex).toEqual({ "b.json": "C:/out/b.json" });
  });

  it("drops an index computed for a tab that is no longer active", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({
      tabs: [makeTab(), makeTab({ path: OTHER, fileName: "b.http" })],
      activePath: HTTP,
    });
    tauriState.tauri = true;
    let release: ((value: Record<string, string>) => void) | null = null;
    apiMock.indexResponseRefs.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          release = resolve;
        }),
    );

    const first = s.getState().refreshResponseRefIndex();
    // Switch tabs without the (Tauri-only) subscription bumping the
    // sequence, so only the post-await identity check can reject it.
    tauriState.tauri = false;
    s.setState({ activePath: OTHER });
    tauriState.tauri = true;
    release!({ "a.json": "C:/out/a.json" });
    await first;

    expect(s.getState().responseRefIndex).toEqual({});
  });

  it("logs index failures without surfacing them", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ tabs: [makeTab()], activePath: HTTP });
    tauriState.tauri = true;
    apiMock.indexResponseRefs.mockRejectedValue(new Error("index down"));
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});

    await s.getState().refreshResponseRefIndex();

    expect(warn).toHaveBeenCalled();
    expect(s.getState().responseRefIndex).toEqual({});
    warn.mockRestore();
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

    expect(apiMock.analyzeBuffer).toHaveBeenCalledWith(HTTP, "### a\nGET http://x/\n", null);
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

describe("tab lifecycle boundaries", () => {
  it("opens a file, selects its first request and remembers the environment", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    const requests = [{ index: 0, name: null, method: "GET", url: "http://x/", line: 2 }];
    apiMock.openFile.mockResolvedValue(openedFile(HTTP, requests));

    await s.getState().openPath(HTTP);

    const tab = s.getState().tabs[0]!;
    expect(tab.path).toBe(HTTP);
    expect(tab.selectedIndex).toBe(0);
    expect(tab.requests).toEqual(requests);
    expect(s.getState().activePath).toBe(HTTP);
  });

  it("activates an already open tab without re-reading it", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ tabs: [makeTab()], activePath: null });

    await s.getState().openPath(HTTP);

    expect(apiMock.openFile).not.toHaveBeenCalled();
    expect(s.getState().activePath).toBe(HTTP);
  });

  it("deduplicates two concurrent opens of the same path", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    let release!: (value: unknown) => void;
    apiMock.openFile.mockReturnValue(
      new Promise((resolve) => {
        release = resolve;
      }),
    );

    const first = s.getState().openPath(HTTP);
    const second = s.getState().openPath(HTTP);
    expect(apiMock.openFile).toHaveBeenCalledTimes(1);

    release(openedFile(HTTP));
    await Promise.all([first, second]);
    expect(s.getState().tabs).toHaveLength(1);
  });

  it("leaves the tab list untouched on an open failure and clears the guard", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    apiMock.openFile.mockRejectedValueOnce(new Error("denied"));

    await s.getState().openPath(HTTP);
    expect(s.getState().tabs).toHaveLength(0);

    apiMock.openFile.mockResolvedValue(openedFile(HTTP));
    await s.getState().openPath(HTTP);
    expect(s.getState().tabs).toHaveLength(1);
  });

  it("closes a clean tab and activates its neighbour", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    const other = `${ROOT}\b.http`;
    s.setState({
      tabs: [makeTab(), makeTab({ path: other, fileName: "b.http" })],
      activePath: HTTP,
    });

    await s.getState().closeTab(HTTP);

    expect(s.getState().tabs.map((tab) => tab.path)).toEqual([other]);
    expect(s.getState().activePath).toBe(other);
  });

  it("keeps a dirty tab when the close dialog is cancelled", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ tabs: [makeTab({ dirty: true })], activePath: HTTP });
    vi.mocked(message).mockResolvedValueOnce("Cancel");

    await s.getState().closeTab(HTTP);
    expect(s.getState().tabs).toHaveLength(1);
  });

  it("discards a dirty tab when the dialog says so", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ tabs: [makeTab({ dirty: true })], activePath: HTTP });
    vi.mocked(message).mockResolvedValueOnce("Discard");

    await s.getState().closeTab(HTTP);
    expect(s.getState().tabs).toHaveLength(0);
  });

  it("keeps a dirty tab when saving fails during close", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ tabs: [makeTab({ dirty: true })], activePath: HTTP });
    vi.mocked(message).mockResolvedValueOnce("Save");
    apiMock.saveFile.mockRejectedValueOnce(new Error("disk full"));

    await s.getState().closeTab(HTTP);
    expect(s.getState().tabs).toHaveLength(1);
  });

  it("closes a dirty tab after a successful save", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ tabs: [makeTab({ dirty: true })], activePath: HTTP });
    vi.mocked(message).mockResolvedValueOnce("Save");
    apiMock.saveFile.mockResolvedValue({ status: "saved" });

    await s.getState().closeTab(HTTP);
    expect(s.getState().tabs).toHaveLength(0);
  });

  it("shows the settings view again when the active tab is re-activated", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ tabs: [makeTab()], activePath: HTTP, settingsActive: true });

    s.getState().activateTab(HTTP);
    expect(s.getState().settingsActive).toBe(false);
  });

  it("ignores activation of a path that is not open", async () => {
    const { store } = await loadStore();
    const s = store.useStore;

    s.getState().activateTab(HTTP);
    expect(s.getState().activePath).toBeNull();
  });

  it("increments the tree-select request sequence", async () => {
    const { store } = await loadStore();
    const s = store.useStore;

    s.getState().selectInTree(HTTP);
    s.getState().selectInTree(HTTP);
    expect(s.getState().treeSelectRequest).toEqual({ path: HTTP, seq: 2 });
  });
});

describe("settings slice boundaries", () => {
  const saved = {
    skin: "console",
    language: "en",
    workspace_roots: [],
  } as unknown as never;

  it("opens the settings pseudo-tab and preserves the selected category", async () => {
    const { store } = await loadStore();
    const s = store.useStore;

    s.getState().openSettings("editor");
    expect(s.getState().settingsOpen).toBe(true);
    expect(s.getState().settingsActive).toBe(true);
    expect(s.getState().settingsCategory).toBe("editor");

    s.getState().openSettings();
    expect(s.getState().settingsCategory).toBe("editor");
  });

  it("closes settings and clears its draft state", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ settingsOpen: true, settingsActive: true, settingsDirty: true });

    s.getState().closeSettings();

    expect(s.getState().settingsOpen).toBe(false);
    expect(s.getState().settingsActive).toBe(false);
    expect(s.getState().settingsDirty).toBe(false);
  });

  it("does not activate settings that are not open", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ settingsOpen: false });

    s.getState().activateSettings();
    expect(s.getState().settingsActive).toBe(false);
  });

  it("activates an open settings tab", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ settingsOpen: true, settingsActive: false });

    s.getState().activateSettings();
    expect(s.getState().settingsActive).toBe(true);
  });

  it("closes immediately when there are no unsaved edits", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ settingsOpen: true, settingsDirty: false });

    await s.getState().requestCloseSettings();
    expect(s.getState().settingsOpen).toBe(false);
  });

  it("keeps settings open when the discard dialog is declined", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ settingsOpen: true, settingsDirty: true });
    vi.mocked(ask).mockResolvedValueOnce(false);

    await s.getState().requestCloseSettings();
    expect(s.getState().settingsOpen).toBe(true);
  });

  it("closes after the discard dialog is accepted", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ settingsOpen: true, settingsDirty: true });
    vi.mocked(ask).mockResolvedValueOnce(true);

    await s.getState().requestCloseSettings();
    expect(s.getState().settingsOpen).toBe(false);
  });

  it("closes when the dialog backend is unavailable", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ settingsOpen: true, settingsDirty: true });
    vi.mocked(ask).mockRejectedValueOnce(new Error("no dialog"));

    await s.getState().requestCloseSettings();
    expect(s.getState().settingsOpen).toBe(false);
  });

  it("commits a skin change only when it differs from the saved snapshot", async () => {
    const { store } = await loadStore();
    const s = store.useStore;

    await s.getState().commitSkin("console");
    expect(apiMock.saveSettings).not.toHaveBeenCalled();

    s.setState({ settings: saved });
    await s.getState().commitSkin("console");
    expect(apiMock.saveSettings).not.toHaveBeenCalled();

    apiMock.saveSettings.mockResolvedValue(undefined);
    await s.getState().commitSkin("rack");
    expect(apiMock.saveSettings).toHaveBeenCalledWith(expect.objectContaining({ skin: "rack" }));
    expect(s.getState().settings).toMatchObject({ skin: "rack" });
  });

  it("keeps the saved settings when a skin save fails", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ settings: saved });
    apiMock.saveSettings.mockRejectedValueOnce(new Error("disk"));

    await s.getState().commitSkin("rack");
    expect(s.getState().settings).toMatchObject({ skin: "console" });
  });

  it("tracks the dirty flag and the registered save callback", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    const save = vi.fn(async () => {});

    s.getState().setSettingsDirty(true);
    expect(s.getState().settingsDirty).toBe(true);
    s.getState().setSettingsDirty(false);
    expect(s.getState().settingsDirty).toBe(false);

    s.getState().registerSettingsSave(save);
    expect(s.getState().settingsSave).toBe(save);
  });
});

describe("external change detection boundaries", () => {
  it("marks a clean tab's disk content missing without opening a conflict", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ tabs: [makeTab()], activePath: HTTP });
    apiMock.readFile.mockResolvedValue(null);

    s.getState().handleFileChanges([HTTP]);
    await vi.advanceTimersByTimeAsync(0);

    expect(s.getState().conflicts).toEqual([]);
    expect(s.getState().tabs[0]!.lastDiskContent).toBeNull();
  });

  it("opens a conflict when a dirty tab disappears from disk", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({
      tabs: [
        makeTab({ dirty: true, content: "edited", mergeBase: "base", lastDiskContent: "base" }),
      ],
      activePath: HTTP,
    });
    apiMock.readFile.mockResolvedValue(null);

    s.getState().handleFileChanges([HTTP]);
    await vi.advanceTimersByTimeAsync(0);

    expect(s.getState().conflicts).toHaveLength(1);
    expect(s.getState().conflicts[0]).toMatchObject({ path: HTTP, diskContent: null });
  });

  it("opens a conflict when a dirty tab changed on disk", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({
      tabs: [
        makeTab({ dirty: true, content: "edited", mergeBase: "base", lastDiskContent: "base" }),
      ],
      activePath: HTTP,
    });
    apiMock.readFile.mockResolvedValue("disk");

    s.getState().handleFileChanges([HTTP]);
    await vi.advanceTimersByTimeAsync(0);

    expect(s.getState().conflicts).toHaveLength(1);
    expect(s.getState().conflicts[0]).toMatchObject({
      path: HTTP,
      diskContent: "disk",
      bufferContent: "edited",
    });
  });

  it("silently reloads a clean tab whose disk content changed", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({
      tabs: [makeTab({ content: "base", mergeBase: "base", lastDiskContent: "base" })],
      activePath: HTTP,
    });
    apiMock.readFile.mockResolvedValue("disk");
    apiMock.openFile.mockResolvedValue(openedFile(HTTP));

    s.getState().handleFileChanges([HTTP]);
    await vi.advanceTimersByTimeAsync(0);

    expect(s.getState().conflicts).toEqual([]);
    expect(s.getState().tabs[0]!.content).toBe("### a\nGET http://x/\n");
    expect(s.getState().tabs[0]!.dirty).toBe(false);
  });
});

describe("run result and error boundaries", () => {
  it("keeps partial results and opens the console on a structured run failure", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ tabs: [makeTab()], activePath: HTTP });
    apiMock.run.mockResolvedValue({
      results: [makeResult()],
      error: { kind: "other", message: "boom", stack: [] },
      pending_logs: [],
      pending_traces: [],
    });

    await s.getState().runAll();

    expect(s.getState().running).toBe(false);
    expect(s.getState().tabs[0]!.results).toHaveLength(1);
    expect(s.getState().scriptConsole).toHaveLength(1);
    expect(s.getState().scriptConsole[0]!.error).toMatchObject({ message: "boom" });
  });

  it("inserts an auto-saved response reference into the owning block", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    const content = "### a\nGET http://x/\n";
    s.setState({ tabs: [makeTab({ content })], activePath: HTTP });
    const result = makeResult();
    result.request.line = 2;
    (result as unknown as { auto_saved: unknown }).auto_saved = {
      path: "C:/ws/a-response.json",
    };
    apiMock.run.mockResolvedValue({
      results: [result],
      error: null,
      pending_logs: [],
      pending_traces: [],
    });

    await s.getState().runAll();

    const tab = s.getState().tabs[0]!;
    expect(tab.content).toContain("<> a-response.json");
    expect(tab.dirty).toBe(true);
  });

  it("runs the selected request by its parser index", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    const requests = [
      { index: 0, name: null, method: "GET", url: "http://x/", line: 2 },
      { index: 1, name: "second", method: "POST", url: "http://x/2", line: 4 },
    ];
    s.setState({
      tabs: [makeTab({ requests, selectedIndex: 1 })],
      activePath: HTTP,
    });
    apiMock.run.mockResolvedValue({
      results: [makeResult()],
      error: null,
      pending_logs: [],
      pending_traces: [],
    });

    await s.getState().runSelected();

    expect(apiMock.run.mock.calls[0][0]).toMatchObject({ index: 1, all: false });
  });

  it("surfaces a standalone script report and its error", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({
      tabs: [makeTab({ kind: "interceptor", fileName: "a.interceptor.js" })],
      activePath: HTTP,
    });
    apiMock.runScript.mockResolvedValue({
      logs: [],
      traces: [],
      error: { kind: "interceptor", message: "bad hook", stack: [] },
      request_after: null,
      response_after: null,
      duration_ms: 5,
    });

    await s.getState().runScript();

    expect(s.getState().running).toBe(false);
    expect(s.getState().scriptConsole).toHaveLength(1);
    expect(s.getState().scriptConsole[0]!.error).toMatchObject({ message: "bad hook" });
  });

  it("refuses to run a standalone script while offline", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({
      tabs: [makeTab({ kind: "interceptor", fileName: "a.interceptor.js" })],
      activePath: HTTP,
      offline: true,
    });

    await s.getState().runScript();
    expect(apiMock.runScript).not.toHaveBeenCalled();
    expect(s.getState().running).toBe(false);
  });
});

describe("run slice edge paths", () => {
  const okOutcome = (results: RunResult[] = [makeResult()]) => ({
    results,
    error: null,
    pending_logs: [],
    pending_traces: [],
  });

  it("runSelected falls back when there is no runnable selection", async () => {
    const { store } = await loadStore();
    const s = store.useStore;

    s.setState({ tabs: [], activePath: null });
    await s.getState().runSelected();
    expect(apiMock.run).not.toHaveBeenCalled();

    s.setState({ tabs: [makeTab({ kind: "interceptor" })], activePath: HTTP });
    await s.getState().runSelected();
    expect(apiMock.run).not.toHaveBeenCalled();

    apiMock.run.mockResolvedValue(okOutcome());
    s.setState({ tabs: [makeTab()], activePath: HTTP });
    await s.getState().runSelected();
    expect(apiMock.run).toHaveBeenLastCalledWith(
      expect.objectContaining({ all: false, index: null }),
    );

    // A stale selected index (request list changed under it) runs the
    // first request instead of sending an out-of-range index.
    s.setState({
      tabs: [
        makeTab({
          requests: [{ index: 0, name: null, method: "GET", url: "http://x/", line: 1 }],
          selectedIndex: 4,
        }),
      ],
      activePath: HTTP,
    });
    await s.getState().runSelected();
    expect(apiMock.run).toHaveBeenLastCalledWith(
      expect.objectContaining({ all: false, index: null }),
    );
  });

  it("aborts before sending when the pre-run save conflicts", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({
      tabs: [makeTab({ content: "x\n", dirty: true, lastDiskContent: "x\n" })],
      activePath: HTTP,
    });
    apiMock.saveFile.mockResolvedValue({ status: "conflict", disk_content: "other\n" });

    await s.getState().runSelected();

    expect(apiMock.run).not.toHaveBeenCalled();
    expect(s.getState().running).toBe(false);
    expect(s.getState().conflicts).toHaveLength(1);
  });

  it("aborts when the tab disappears during the pre-run save", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({
      tabs: [makeTab({ content: "x\n", dirty: true, lastDiskContent: "x\n" })],
      activePath: HTTP,
    });
    apiMock.saveFile.mockImplementation(async () => {
      s.setState({ tabs: [] });
      return { status: "saved" };
    });

    await s.getState().runSelected();

    expect(apiMock.run).not.toHaveBeenCalled();
  });

  it("shows script output from a successful batch in the console", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ tabs: [makeTab()], activePath: HTTP });
    const result = makeResult();
    result.logs = [{ level: "log", message: "hi", file: null, phase: null }];
    apiMock.run.mockResolvedValue(okOutcome([result]));

    await s.getState().runAll();

    const entry = s.getState().scriptConsole[0]!;
    expect(entry.runs).toHaveLength(1);
    expect(entry.runs![0]!.logs).toHaveLength(1);
  });

  it("skips reference insertion when the buffer changed mid-run", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    const content = "### probe\nGET http://x/\n";
    s.setState({ tabs: [makeTab({ content })], activePath: HTTP });
    const result = makeResult();
    result.request.line = 2;
    (result as { auto_saved?: unknown }).auto_saved = {
      path: "C:/ws/a-response.json",
    };
    apiMock.run.mockImplementation(async () => {
      const tab = s.getState().tabs[0]!;
      s.setState({ tabs: [{ ...tab, content: `${content}# edited\n` }] });
      return okOutcome([result]);
    });

    await s.getState().runAll();

    expect(s.getState().tabs[0]!.content).toBe(`${content}# edited\n`);
    const entries = await notifyEntries();
    expect(
      entries.some(
        (entry) => entry.detail === "The editor content changed while the request was running",
      ),
    ).toBe(true);
  });

  it("collapses auto-save failures into one warning with an overflow count", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ tabs: [makeTab()], activePath: HTTP });
    const results = ["a", "b", "c", "d"].map((message) => {
      const result = makeResult();
      result.auto_save_error = message;
      return result;
    });
    apiMock.run.mockResolvedValue(okOutcome(results));

    await s.getState().runAll();

    const entries = await notifyEntries();
    const warning = entries.find((entry) => entry.level === "warning");
    expect(warning).toBeDefined();
    expect(warning!.detail).toContain("a");
    expect(warning!.detail).toContain("(+1)");
  });

  it("reports a backend run failure and always clears running", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ tabs: [makeTab()], activePath: HTTP });
    apiMock.run.mockRejectedValue(new Error("ipc down"));

    await s.getState().runAll();

    expect(s.getState().running).toBe(false);
    const entries = await notifyEntries();
    expect(entries.some((entry) => entry.detail?.includes("ipc down"))).toBe(true);
  });

  it("runScript requires an interceptor tab and a free runner", async () => {
    const { store } = await loadStore();
    const s = store.useStore;

    s.setState({ tabs: [makeTab()], activePath: HTTP });
    await s.getState().runScript();
    expect(apiMock.runScript).not.toHaveBeenCalled();

    s.setState({
      tabs: [makeTab({ kind: "interceptor", fileName: "a.interceptor.js" })],
      activePath: HTTP,
      running: true,
    });
    await s.getState().runScript();
    expect(apiMock.runScript).not.toHaveBeenCalled();
  });

  it("runScript aborts when its save conflicts or the tab closes", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    const script = makeTab({
      kind: "interceptor",
      fileName: "a.interceptor.js",
      content: "export {}",
      dirty: true,
      lastDiskContent: "export {}",
    });

    s.setState({ tabs: [script], activePath: HTTP });
    apiMock.saveFile.mockResolvedValue({ status: "conflict", disk_content: "other" });
    await s.getState().runScript();
    expect(apiMock.runScript).not.toHaveBeenCalled();
    expect(s.getState().running).toBe(false);

    s.setState({ tabs: [script], activePath: HTTP });
    apiMock.saveFile.mockImplementation(async () => {
      s.setState({ tabs: [] });
      return { status: "saved" };
    });
    await s.getState().runScript();
    expect(apiMock.runScript).not.toHaveBeenCalled();
  });

  it("runScript pairs with the sibling .http tab's request and environment", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    const script = makeTab({
      path: `${ROOT}\\a.interceptor.js`,
      fileName: "a.interceptor.js",
      kind: "interceptor",
      content: "export {}",
    });
    const sibling = makeTab({
      requests: [
        { index: 0, name: "first", method: "GET", url: "http://x/", line: 2 },
        { index: 1, name: "second", method: "POST", url: "http://x/2", line: 4 },
      ],
      selectedIndex: 1,
      activeEnv: "dev",
    });
    s.setState({ tabs: [script, sibling], activePath: script.path });
    apiMock.runScript.mockResolvedValue({
      logs: [],
      traces: [],
      error: null,
      request_after: null,
      response_after: null,
      duration_ms: 1,
    });

    await s.getState().runScript();

    expect(apiMock.runScript).toHaveBeenCalledWith(
      expect.objectContaining({
        scriptPath: script.path,
        httpPath: HTTP,
        requestName: "second",
        requestIndex: 1,
        environment: "dev",
        syntheticResponse: true,
      }),
    );
    expect(s.getState().scriptConsole).toHaveLength(1);
  });

  it("runScript saves a dirty sibling and aborts when that save conflicts", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    const script = makeTab({
      path: `${ROOT}\\a.interceptor.js`,
      fileName: "a.interceptor.js",
      kind: "interceptor",
      content: "export {}",
    });
    const sibling = makeTab({ content: "x\n", dirty: true, lastDiskContent: "x\n" });

    s.setState({ tabs: [script, sibling], activePath: script.path });
    apiMock.saveFile.mockResolvedValue({ status: "saved" });
    apiMock.runScript.mockResolvedValue({
      logs: [],
      traces: [],
      error: null,
      request_after: null,
      response_after: null,
      duration_ms: 1,
    });
    await s.getState().runScript();
    expect(apiMock.saveFile).toHaveBeenCalledWith(HTTP, "x\n", "x\n");
    expect(apiMock.runScript).toHaveBeenCalled();

    apiMock.runScript.mockClear();
    s.setState({ tabs: [script, { ...sibling, dirty: true }], activePath: script.path });
    apiMock.saveFile.mockResolvedValue({ status: "conflict", disk_content: "other" });
    await s.getState().runScript();
    expect(apiMock.runScript).not.toHaveBeenCalled();
  });

  it("runScript reports a backend failure", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({
      tabs: [
        makeTab({
          path: `${ROOT}\\a.interceptor.js`,
          fileName: "a.interceptor.js",
          kind: "interceptor",
          content: "export {}",
        }),
      ],
      activePath: `${ROOT}\\a.interceptor.js`,
    });
    apiMock.runScript.mockRejectedValue(new Error("preview crashed"));

    await s.getState().runScript();

    expect(s.getState().running).toBe(false);
    const entries = await notifyEntries();
    expect(entries.some((entry) => entry.detail?.includes("preview crashed"))).toBe(true);
  });
});

describe("history rerun boundaries", () => {
  const entry = (overrides: Partial<HistoryEntry> = {}): HistoryEntry => ({
    id: "h1",
    path: HTTP,
    fileName: "a.http",
    ranAt: 1,
    result: makeResult(),
    ...overrides,
  });

  const summaries = [
    { index: 0, name: "probe", method: "GET", url: "http://127.0.0.1/probe", line: 1 },
  ];

  it("guards offline, running, and unknown ids before any I/O", async () => {
    const { store } = await loadStore();
    const s = store.useStore;

    s.setState({ history: [entry()], offline: true });
    await s.getState().rerunHistory("h1");
    expect(apiMock.openFile).not.toHaveBeenCalled();
    expect(apiMock.run).not.toHaveBeenCalled();

    s.setState({ history: [entry()], offline: false, running: true });
    await s.getState().rerunHistory("h1");
    expect(apiMock.openFile).not.toHaveBeenCalled();

    s.setState({ history: [entry()], running: false });
    await s.getState().rerunHistory("unknown");
    expect(apiMock.openFile).not.toHaveBeenCalled();
  });

  it("reruns from the open tab's live buffer and environment", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    const content = "### probe\nGET http://127.0.0.1/probe\n";
    s.setState({
      tabs: [makeTab({ content, activeEnv: "dev" })],
      activePath: HTTP,
      history: [entry()],
    });
    apiMock.listRequests.mockResolvedValue(summaries);
    apiMock.run.mockResolvedValue({
      results: [makeResult()],
      error: null,
      pending_logs: [],
      pending_traces: [],
    });

    await s.getState().rerunHistory("h1");

    expect(apiMock.run).toHaveBeenCalledWith(
      expect.objectContaining({
        path: HTTP,
        content,
        environment: "dev",
        index: 0,
        all: false,
      }),
    );
  });

  it("reopens the source file when no tab holds it", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    const result = makeResult();
    result.selected_environment = "prod";
    s.setState({ history: [entry({ result })] });
    apiMock.openFile.mockResolvedValue(openedFile(HTTP));
    apiMock.listRequests.mockResolvedValue(summaries);
    apiMock.run.mockResolvedValue({
      results: [makeResult()],
      error: null,
      pending_logs: [],
      pending_traces: [],
    });

    await s.getState().rerunHistory("h1");

    expect(apiMock.openFile).toHaveBeenCalledWith(HTTP);
    expect(apiMock.run).toHaveBeenCalledWith(
      expect.objectContaining({
        content: "### a\nGET http://x/\n",
        environment: "prod",
        index: 0,
      }),
    );
  });

  it("reports an unreadable source file and stops", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ history: [entry()] });
    apiMock.openFile.mockRejectedValue(new Error("gone"));

    await s.getState().rerunHistory("h1");

    expect(apiMock.listRequests).not.toHaveBeenCalled();
    expect(apiMock.run).not.toHaveBeenCalled();
    const { useNotifications } = await import("./notifications");
    expect(useNotifications.getState().entries.some((item) => item.detail?.includes("gone"))).toBe(
      true,
    );
  });

  it("reports a request missing from the re-parsed source", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    const content = "### renamed\nGET http://127.0.0.1/probe\n";
    s.setState({
      tabs: [makeTab({ content })],
      activePath: HTTP,
      history: [entry()],
    });
    apiMock.listRequests.mockResolvedValue([]);

    await s.getState().rerunHistory("h1");

    expect(apiMock.run).not.toHaveBeenCalled();
    const { useNotifications } = await import("./notifications");
    const found = useNotifications.getState().entries.find((item) => item.detail === "probe");
    expect(found).toBeDefined();
  });

  it("falls back to an empty summary list when re-parsing fails", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ history: [entry()] });
    apiMock.openFile.mockResolvedValue(openedFile(HTTP));
    apiMock.listRequests.mockRejectedValue(new Error("parse crashed"));

    await s.getState().rerunHistory("h1");

    expect(apiMock.run).not.toHaveBeenCalled();
    const { useNotifications } = await import("./notifications");
    expect(useNotifications.getState().entries.some((item) => item.detail === "probe")).toBe(true);
  });
});

describe("composition root actions", () => {
  const settingsWithIdle = (secs: number) => ({ auto_save_idle_secs: secs }) as unknown as never;

  it("marks edits dirty and runs the coalesced idle save", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({
      tabs: [makeTab()],
      activePath: HTTP,
      settings: settingsWithIdle(2),
    });
    apiMock.saveFile.mockResolvedValue({ status: "saved" });

    s.getState().setContent("GET http://x/\n");
    const tab = () => s.getState().tabs[0]!;
    expect(tab().dirty).toBe(true);
    expect(tab().content).toBe("GET http://x/\n");

    // The refresh debounce fires without waiting for the idle save.
    await vi.advanceTimersByTimeAsync(250);
    expect(apiMock.analyzeBuffer).toHaveBeenCalledWith(HTTP, "GET http://x/\n", null);
    expect(apiMock.saveFile).not.toHaveBeenCalled();

    // Every edit restarts the idle window.
    await vi.advanceTimersByTimeAsync(1_000);
    s.getState().setContent("GET http://x/2\n");
    await vi.advanceTimersByTimeAsync(1_000);
    expect(apiMock.saveFile).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1_000);
    expect(apiMock.saveFile).toHaveBeenCalledWith(HTTP, "GET http://x/2\n", "");
    expect(tab().dirty).toBe(false);
  });

  it("ignores content and selection actions without a live target", async () => {
    const { store } = await loadStore();
    const s = store.useStore;

    s.getState().setContent("x");
    s.getState().selectRequest(2);
    s.getState().setActiveEnv("dev");
    await s.getState().save();
    s.getState().setContentAt(`${ROOT}\\missing.http`, "x");
    expect(apiMock.saveFile).not.toHaveBeenCalled();
    expect(apiMock.analyzeBuffer).not.toHaveBeenCalled();

    // Programmatic store→model sync with unchanged content is a no-op.
    s.setState({ tabs: [makeTab({ content: "same" })], activePath: HTTP });
    s.getState().setContent("same");
    expect(s.getState().tabs[0]!.dirty).toBe(false);
  });

  it("selects a request and switches the environment with a refresh", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ tabs: [makeTab()], activePath: HTTP });

    s.getState().selectRequest(3);
    expect(s.getState().tabs[0]!.selectedIndex).toBe(3);

    s.getState().setActiveEnv("dev");
    expect(s.getState().tabs[0]!.activeEnv).toBe("dev");
    await vi.advanceTimersByTimeAsync(250);
    expect(apiMock.analyzeBuffer).toHaveBeenCalledWith(HTTP, "", "dev");

    // Saving the active tab goes through the verified write.
    apiMock.saveFile.mockResolvedValue({ status: "saved" });
    s.setState({
      tabs: [makeTab({ content: "x\n", dirty: true, lastDiskContent: "x\n" })],
      activePath: HTTP,
    });
    await s.getState().save();
    expect(apiMock.saveFile).toHaveBeenCalledWith(HTTP, "x\n", "x\n");
  });

  it("syncs the model projection and UI-only fields", async () => {
    const { store } = await loadStore();
    const s = store.useStore;

    s.getState().toggleOffline();
    expect(s.getState().offline).toBe(true);
    s.getState().toggleOffline();
    expect(s.getState().offline).toBe(false);

    s.getState().syncFromModel({
      activePath: HTTP,
      settingsOpen: true,
      settingsActive: false,
    } as never);
    expect(s.getState().activePath).toBe(HTTP);
    expect(s.getState().settingsOpen).toBe(true);

    // Identical projection is ignored (no observable state change).
    s.getState().syncFromModel({
      activePath: HTTP,
      settingsOpen: true,
      settingsActive: false,
    } as never);
    expect(s.getState().settingsOpen).toBe(true);

    s.getState().setPendingReveal({ path: HTTP, line: 4, column: 2 });
    expect(s.getState().pendingReveal).toMatchObject({ line: 4, column: 2 });
    s.getState().setCursor(7, 8);
    expect(s.getState().cursor).toEqual({ line: 7, column: 8 });

    s.getState().requestFold(HTTP, [], "x");
    expect(s.getState().pendingFold).toBeNull();
    s.getState().requestFold(HTTP, [3, 9], "x");
    const seq = s.getState().pendingFold!.seq;
    s.getState().clearPendingFold(seq + 1);
    expect(s.getState().pendingFold).not.toBeNull();
    s.getState().clearPendingFold(seq);
    expect(s.getState().pendingFold).toBeNull();

    const formatter = (() => null) as never;
    s.getState().registerFormatter(formatter);
    expect(s.getState().formatter).toBe(formatter);
  });

  it("reloads environment names after an env tab is saved", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    const envPath = `${ROOT}\\http-client.env.json`;
    s.setState({
      tabs: [
        makeTab({ environments: [], activeEnv: null }),
        makeTab({
          path: envPath,
          fileName: "http-client.env.json",
          kind: "env",
          content: "{}",
          dirty: true,
          lastDiskContent: "{}",
        }),
      ],
      activePath: envPath,
    });
    apiMock.saveFile.mockResolvedValue({ status: "saved" });
    apiMock.openFile.mockResolvedValue({
      ...openedFile(HTTP),
      environments: ["dev", "prod"],
      active_environment: null,
    });

    await s.getState().save();

    const httpTab = s.getState().tabs.find((tab) => tab.path === HTTP)!;
    expect(httpTab.environments).toEqual(["dev", "prod"]);

    // An unreadable .http file keeps its last known environment list.
    apiMock.openFile.mockRejectedValue(new Error("gone"));
    await s.getState().handleFileChanges([`${ROOT}2\\http-client.env.json`]);
    await s.getState().handleFileChanges([`${ROOT}2\\http-client.env.json`]);
    await vi.advanceTimersByTimeAsync(250);
    expect(apiMock.openFile).toHaveBeenCalled();
  });

  it("drops an environment refresh whose tab closed mid-read", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    const envPath = `${ROOT}\\http-client.env.json`;
    s.setState({
      tabs: [
        makeTab({ environments: ["dev"] }),
        makeTab({
          path: envPath,
          fileName: "http-client.env.json",
          kind: "env",
          content: "{}",
          dirty: true,
          lastDiskContent: "{}",
        }),
      ],
      activePath: envPath,
    });
    apiMock.saveFile.mockResolvedValue({ status: "saved" });
    apiMock.openFile.mockImplementation(async () => {
      s.setState({ tabs: s.getState().tabs.filter((tab) => tab.path !== HTTP) });
      return { ...openedFile(HTTP), environments: ["other"] };
    });

    await s.getState().save();
    expect(s.getState().tabs.some((tab) => tab.path === HTTP)).toBe(false);
  });

  it("refreshes inherited headers when a headers file changes", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({
      tabs: [
        makeTab({ inheritedHeaders: [] }),
        makeTab({ path: `${ROOT}\\b.json`, fileName: "b.json", kind: "file" }),
      ],
      activePath: HTTP,
    });
    const block = {
      line: 1,
      header_end_line: 1,
      headers: [
        { name: "X-A", value: "1", force_override: false, file: "", line: null, column: null },
      ],
    };
    apiMock.previewInheritedHeaders.mockResolvedValue({ blocks: [block], warning: null });

    // Coalesced: a second event while the timer runs does not duplicate work.
    s.getState().handleFileChanges([`${ROOT}\\.headers.yml`]);
    s.getState().handleFileChanges([`${ROOT}\\.headers.yml`]);
    await vi.advanceTimersByTimeAsync(250);

    expect(apiMock.previewInheritedHeaders).toHaveBeenCalledTimes(1);
    expect(apiMock.previewInheritedHeaders).toHaveBeenCalledWith(HTTP, "", null);
    expect(s.getState().tabs[0]!.inheritedHeaders).toEqual([block]);
  });

  it("drops a stale inherited-header preview and clears on failure", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ tabs: [makeTab()], activePath: HTTP });
    apiMock.previewInheritedHeaders.mockImplementation(async () => {
      const tab = s.getState().tabs[0]!;
      s.setState({ tabs: [{ ...tab, content: `${tab.content}# edited\n` }] });
      return { blocks: [{ line: 9, header_end_line: 9, headers: [] }], warning: null };
    });

    s.getState().handleFileChanges([`${ROOT}\\.headers.yml`]);
    await vi.advanceTimersByTimeAsync(250);
    expect(s.getState().tabs[0]!.inheritedHeaders).toEqual([]);

    // A rejected preview clears the stale anchors instead of keeping them.
    s.setState({
      tabs: [makeTab({ inheritedHeaders: [{ line: 1, header_end_line: 1, headers: [] }] })],
      activePath: HTTP,
    });
    apiMock.previewInheritedHeaders.mockRejectedValue(new Error("parse"));
    s.getState().handleFileChanges([`${ROOT}\\.headers.yml`]);
    await vi.advanceTimersByTimeAsync(250);
    expect(s.getState().tabs[0]!.inheritedHeaders).toEqual([]);
  });

  it("clears .http analysis on non-http tabs and drops stale results", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({
      tabs: [
        makeTab({
          kind: "file",
          requests: [{ index: 0, name: null, method: "GET", url: "", line: 1 }],
          diagnostics: [],
        }),
      ],
      activePath: HTTP,
    });

    s.getState().setContentAt(HTTP, "{}");
    await vi.advanceTimersByTimeAsync(250);
    expect(s.getState().tabs[0]!.requests).toEqual([]);

    // An .http refresh whose buffer changed mid-flight is discarded.
    s.setState({ tabs: [makeTab({ content: "GET http://x/\n" })], activePath: HTTP });
    apiMock.analyzeBuffer.mockImplementation(async () => {
      const tab = s.getState().tabs[0]!;
      s.setState({ tabs: [{ ...tab, content: `${tab.content}# edited\n` }] });
      return {
        requests: [{ index: 0, name: null, method: "GET", url: "http://x/", line: 1 }],
        diagnostics: [],
        inherited_headers: { blocks: [], warning: null },
      };
    });
    s.getState().setContentAt(HTTP, "GET http://x/2\n");
    await vi.advanceTimersByTimeAsync(250);
    expect(s.getState().tabs[0]!.requests).toEqual([]);

    // A failed analyze clears diagnostics instead of keeping stale ones.
    s.setState({
      tabs: [makeTab({ diagnostics: [{ line: 1, column: 1, message: "old" } as never] })],
      activePath: HTTP,
    });
    apiMock.analyzeBuffer.mockRejectedValue(new Error("backend down"));
    s.getState().setContentAt(HTTP, "GET http://x/3\n");
    await vi.advanceTimersByTimeAsync(250);
    expect(s.getState().tabs[0]!.diagnostics).toEqual([]);
  });

  it("coalesces scans and reports failures unless silent", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ workspaceRoots: [ROOT] });

    let release: ((nodes: unknown) => void) | null = null;
    apiMock.scanWorkspace
      .mockImplementationOnce(
        () =>
          new Promise((resolve) => {
            release = resolve;
          }),
      )
      .mockResolvedValueOnce([]);
    const first = s.getState().rescanWorkspace();
    const second = s.getState().rescanWorkspace();
    await Promise.resolve();
    release!([]);
    await Promise.all([first, second]);
    expect(apiMock.scanWorkspace).toHaveBeenCalledTimes(2);

    // A stale result (roots changed while scanning) is dropped.
    s.setState({ workspaceRoots: [ROOT] });
    apiMock.scanWorkspace.mockImplementationOnce(async () => {
      s.setState({ workspaceRoots: [`${ROOT}2`] });
      return [{ path: `${ROOT}/a.http`, name: "a.http", is_dir: false }];
    });
    await s.getState().rescanWorkspace();
    expect(s.getState().workspace).toEqual([]);

    // Non-silent failure notifies; the silent path only logs.
    apiMock.scanWorkspace.mockRejectedValue(new Error("scan down"));
    await s.getState().rescanWorkspace();
    let notices = await notifyEntries();
    expect(notices.some((entry) => entry.detail?.includes("scan down"))).toBe(true);

    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    apiMock.scanWorkspace.mockRejectedValue(new Error("quiet down"));
    s.getState().scheduleWorkspaceRefresh();
    await vi.advanceTimersByTimeAsync(200);
    notices = await notifyEntries();
    expect(notices.some((entry) => entry.detail?.includes("quiet down"))).toBe(false);
    warn.mockRestore();
  });

  it("opens a picked file and reports picker failures", async () => {
    const { store } = await loadStore();
    const s = store.useStore;

    apiMock.pickFile.mockResolvedValue(null);
    await s.getState().openFilePicker();
    expect(apiMock.openFile).not.toHaveBeenCalled();

    apiMock.pickFile.mockResolvedValue(HTTP);
    apiMock.openFile.mockResolvedValue(openedFile(HTTP));
    await s.getState().openFilePicker();
    expect(apiMock.openFile).toHaveBeenCalledWith(HTTP);
    expect(s.getState().tabs.some((tab) => tab.path === HTTP)).toBe(true);

    apiMock.pickFile.mockRejectedValue(new Error("dialog gone"));
    await s.getState().openFilePicker();
    const notices = await notifyEntries();
    expect(notices.some((entry) => entry.detail?.includes("dialog gone"))).toBe(true);
  });

  it("creates a file with imported content and surfaces backend failures", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ workspaceRoots: [ROOT] });

    expect(await s.getState().createHttpFileWithContent(ROOT, "  ", "x")).toBeTruthy();
    expect(apiMock.createFile).not.toHaveBeenCalled();

    apiMock.createFile.mockRejectedValueOnce("disk full");
    expect(await s.getState().createHttpFileWithContent(ROOT, "imported.http", "GET x")).toBe(
      "disk full",
    );

    apiMock.createFile.mockResolvedValue(undefined);
    apiMock.openFile.mockResolvedValue(openedFile(`${ROOT}\\imported.http`));
    expect(await s.getState().createHttpFileWithContent(ROOT, "imported.http", "GET x")).toBeNull();
    expect(apiMock.createFile).toHaveBeenCalledWith(
      expect.stringMatching(/imported\.http$/),
      "GET x",
    );
    expect(apiMock.scanWorkspace).toHaveBeenCalled();
    expect(apiMock.openFile).toHaveBeenCalledWith(expect.stringMatching(/imported\.http$/));
  });

  it("opens an existing env file on the second new-environment click", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    const envPath = `${ROOT}\\http-client.env.json`;
    apiMock.createFile.mockRejectedValue(`file already exists: ${envPath}`);
    apiMock.openFile.mockResolvedValue(openedFile(envPath));

    await s.getState().newEnvironmentFile(ROOT);

    expect(apiMock.openFile).toHaveBeenCalledWith(envPath);
  });

  it("creates env and headers files and refreshes what they affect", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ tabs: [makeTab()], activePath: HTTP });
    apiMock.createFile.mockResolvedValue(undefined);
    apiMock.readFile.mockResolvedValue(null);
    apiMock.openFile.mockImplementation(async (path: string) => openedFile(path));

    expect(await s.getState().createNewFile("env", ROOT, "http-client.env.json")).toBeNull();
    expect(apiMock.openFile).toHaveBeenCalledWith(expect.stringMatching(/http-client\.env\.json$/));

    expect(await s.getState().createNewFile("headers", ROOT, ".headers.yml")).toBeNull();
    await vi.advanceTimersByTimeAsync(250);
    expect(apiMock.previewInheritedHeaders).toHaveBeenCalledWith(HTTP, "", null);
  });

  it("refuses a second headers file in the same directory", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    apiMock.readFile.mockImplementation(async (path: string) =>
      path.endsWith(".headers.yml") ? "X-A: 1\n" : null,
    );

    const error = await s.getState().createNewFile("headers", ROOT, ".headers.json");
    expect(error).toBeTruthy();
    expect(apiMock.createFile).not.toHaveBeenCalled();
  });

  it("drops a stale failed analyze instead of clearing diagnostics", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    const diagnostics = [{ line: 1, column: 1, message: "old" } as never];
    s.setState({ tabs: [makeTab({ diagnostics })], activePath: HTTP });
    apiMock.analyzeBuffer.mockImplementation(async () => {
      const tab = s.getState().tabs[0]!;
      s.setState({ tabs: [{ ...tab, content: `${tab.content}# edited\n` }] });
      throw new Error("late failure");
    });

    s.getState().setContentAt(HTTP, "GET http://x/\n");
    await vi.advanceTimersByTimeAsync(250);

    expect(s.getState().tabs[0]!.diagnostics).toEqual(diagnostics);
  });

  it("ignores a scheduled refresh for a path with no tab", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ tabs: [makeTab()], activePath: HTTP });

    s.getState().setActiveEnv("dev", `${ROOT}\\ghost.http`);
    await vi.advanceTimersByTimeAsync(250);

    expect(apiMock.analyzeBuffer).not.toHaveBeenCalled();
  });

  it("syncs the workspace watcher and warns once when it fails", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    tauriState.tauri = true;
    apiMock.pickWorkspaceRoot.mockResolvedValue([ROOT, ROOT.toLowerCase()]);
    apiMock.watchWorkspace.mockResolvedValue({
      watched: [],
      failed: [{ path: ROOT, error: "denied" }],
    });

    await s.getState().addFolder();
    await vi.advanceTimersByTimeAsync(0);

    expect(s.getState().workspaceRoots).toEqual([ROOT]);
    expect(apiMock.watchWorkspace).toHaveBeenCalledWith([ROOT]);
    let notices = await notifyEntries();
    expect(notices.filter((entry) => entry.detail?.includes("denied"))).toHaveLength(1);

    // The warning is per session: a later failure stays quiet.
    await s.getState().addFolder();
    await vi.advanceTimersByTimeAsync(0);
    notices = await notifyEntries();
    expect(notices.filter((entry) => entry.detail?.includes("denied"))).toHaveLength(1);
  });

  it("warns when the watcher cannot be rebuilt at all", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    tauriState.tauri = true;
    apiMock.pickWorkspaceRoot.mockResolvedValue([ROOT]);
    apiMock.watchWorkspace.mockRejectedValue(new Error("watcher down"));

    await s.getState().addFolder();
    await vi.advanceTimersByTimeAsync(0);

    const notices = await notifyEntries();
    expect(notices.some((entry) => entry.detail?.includes("watcher down"))).toBe(true);
  });

  it("restores a session and writes imported environments through the store", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ workspaceRoots: [ROOT] });
    apiMock.scanWorkspace.mockResolvedValue([]);
    await s.getState().restoreSession();

    apiMock.readFile.mockResolvedValue(null);
    apiMock.createFile.mockResolvedValue(undefined);
    const failure = await s.getState().writeImportEnvironment(ROOT, "imported", {
      host: "https://example.com",
    });
    expect(failure).toBeNull();
    expect(apiMock.createFile).toHaveBeenCalledWith(
      expect.stringMatching(/http-client\.env\.json$/),
      expect.stringContaining("imported"),
    );
  });

  it("reports a generic failure when creating the env file", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    apiMock.createFile.mockRejectedValue("disk full");

    await s.getState().newEnvironmentFile(ROOT);

    const notices = await notifyEntries();
    expect(notices.some((entry) => entry.detail === "disk full")).toBe(true);
  });
});

describe("history selection boundaries", () => {
  const entry = (id: string) => ({
    id,
    path: HTTP,
    fileName: "a.http",
    ranAt: 1,
    result: makeResult(),
  });

  it("selects an existing entry and ignores an unknown id", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ history: [entry("h1"), entry("h2")], selectedHistoryId: null });

    s.getState().selectHistory("h2");
    expect(s.getState().selectedHistoryId).toBe("h2");

    s.getState().selectHistory("missing");
    expect(s.getState().selectedHistoryId).toBe("h2");
  });

  it("deletes an entry, clears its selection and persists the remainder", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ history: [entry("h1"), entry("h2")], selectedHistoryId: "h1" });

    s.getState().deleteHistory("h1");
    expect(s.getState().history.map((row) => row.id)).toEqual(["h2"]);
    expect(s.getState().selectedHistoryId).toBeNull();

    await vi.advanceTimersByTimeAsync(800);
    expect(apiMock.saveHistory).toHaveBeenCalledTimes(1);
  });

  it("keeps the selection when a different entry is deleted", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ history: [entry("h1"), entry("h2")], selectedHistoryId: "h2" });

    s.getState().deleteHistory("h1");
    expect(s.getState().selectedHistoryId).toBe("h2");
  });
});

describe("workspace folder and refresh boundaries", () => {
  it("adds a picked root and rescans", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    apiMock.pickWorkspaceRoot.mockResolvedValue([ROOT]);
    apiMock.scanWorkspace.mockResolvedValue([]);

    await s.getState().addFolder();

    expect(s.getState().workspaceRoots).toEqual([ROOT]);
    expect(apiMock.scanWorkspace).toHaveBeenCalled();
  });

  it("does nothing when the add-folder picker is cancelled", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    apiMock.pickWorkspaceRoot.mockResolvedValue(null);
    s.setState({ workspaceRoots: [ROOT] });

    await s.getState().addFolder();
    expect(s.getState().workspaceRoots).toEqual([ROOT]);
  });

  it("removes a root and rescans", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ workspaceRoots: [ROOT] });
    apiMock.removeWorkspaceRoot.mockResolvedValue([]);
    apiMock.scanWorkspace.mockResolvedValue([]);

    await s.getState().removeFolder(ROOT);
    expect(s.getState().workspaceRoots).toEqual([]);
  });

  it("surfaces add/remove failures without corrupting the roots", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ workspaceRoots: [ROOT] });
    apiMock.pickWorkspaceRoot.mockRejectedValueOnce(new Error("dialog"));
    apiMock.removeWorkspaceRoot.mockRejectedValueOnce(new Error("disk"));

    await s.getState().addFolder();
    await s.getState().removeFolder(ROOT);
    expect(s.getState().workspaceRoots).toEqual([ROOT]);
  });

  it("clears the response index outside Tauri or for non-http tabs", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ responseRefIndex: { a: 1 } as never, tabs: [], activePath: null });

    await s.getState().refreshResponseRefIndex();
    expect(s.getState().responseRefIndex).toEqual({});
  });

  it("coalesces workspace refresh events into one silent rescan", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ workspaceRoots: [ROOT] });
    apiMock.scanWorkspace.mockResolvedValue([]);
    s.getState().scheduleWorkspaceRefresh();
    s.getState().scheduleWorkspaceRefresh();
    await vi.advanceTimersByTimeAsync(210);

    expect(apiMock.scanWorkspace).toHaveBeenCalledTimes(1);
  });
});

describe("conflict resolution boundaries", () => {
  const conflict = (overrides: Record<string, unknown> = {}) => ({
    path: HTTP,
    fileName: "a.http",
    diskContent: "disk",
    bufferContent: "edited",
    baseContent: "base",
    merged: null,
    mergeUnavailable: true,
    ...overrides,
  });

  const dirtyTab = () =>
    makeTab({ dirty: true, content: "edited", mergeBase: "base", lastDiskContent: "base" });

  it("reloads the disk version when the buffer still matches the prompt", async () => {
    const { store, runtime } = await loadStore();
    const s = store.useStore;
    runtime.externalChecksBusy.add(HTTP);
    s.setState({ tabs: [dirtyTab()], activePath: HTTP, conflicts: [conflict()] });
    apiMock.openFile.mockResolvedValue(openedFile(HTTP));

    await s.getState().resolveConflictReload(HTTP);

    expect(s.getState().conflicts).toEqual([]);
    expect(s.getState().tabs[0]!.content).toBe("### a\nGET http://x/\n");
    expect(s.getState().tabs[0]!.dirty).toBe(false);
  });

  it("refreshes the prompt instead of discarding edits typed after it opened", async () => {
    const { store, runtime } = await loadStore();
    const s = store.useStore;
    runtime.externalChecksBusy.add(HTTP);
    const tab = makeTab({ dirty: true, content: "edited twice", mergeBase: "base" });
    s.setState({ tabs: [tab], activePath: HTTP, conflicts: [conflict()] });

    await s.getState().resolveConflictReload(HTTP);

    expect(apiMock.openFile).not.toHaveBeenCalled();
    expect(s.getState().conflicts).toHaveLength(1);
    expect(s.getState().conflicts[0]!.bufferContent).toBe("edited twice");
    expect(s.getState().tabs[0]!.content).toBe("edited twice");
  });

  it("keeps the buffer and accepts the observed disk version as the save base", async () => {
    const { store, runtime } = await loadStore();
    const s = store.useStore;
    runtime.externalChecksBusy.add(HTTP);
    s.setState({ tabs: [dirtyTab()], activePath: HTTP, conflicts: [conflict()] });

    s.getState().resolveConflictKeep(HTTP);

    expect(s.getState().conflicts).toEqual([]);
    expect(s.getState().tabs[0]!.lastDiskContent).toBe("disk");
    expect(s.getState().tabs[0]!.content).toBe("edited");
  });

  it("closes the tab without saving when the conflict is discarded", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ tabs: [dirtyTab()], activePath: HTTP, conflicts: [conflict()] });

    s.getState().resolveConflictClose(HTTP);

    expect(s.getState().tabs).toEqual([]);
    expect(s.getState().conflicts).toEqual([]);
  });

  it("reports a missing conflict and a buffer changed after the prompt", async () => {
    const { store, runtime } = await loadStore();
    const s = store.useStore;
    runtime.externalChecksBusy.add(HTTP);
    s.setState({ tabs: [dirtyTab()], activePath: HTTP, conflicts: [] });
    expect(await s.getState().applyMergedContent(HTTP, "merged")).toBe("missing");

    s.setState({ tabs: [makeTab({ dirty: true, content: "newer" })], conflicts: [conflict()] });
    expect(await s.getState().applyMergedContent(HTTP, "merged")).toBe("buffer-changed");
    expect(s.getState().conflicts[0]!.bufferContent).toBe("newer");
  });

  it("writes a merged buffer and resolves the conflict", async () => {
    const { store, runtime } = await loadStore();
    const s = store.useStore;
    runtime.externalChecksBusy.add(HTTP);
    s.setState({ tabs: [dirtyTab()], activePath: HTTP, conflicts: [conflict()] });
    apiMock.saveFile.mockResolvedValue({ status: "saved" });

    expect(await s.getState().applyMergedContent(HTTP, "merged")).toBe("applied");
    expect(apiMock.saveFile).toHaveBeenCalledWith(HTTP, "merged", "disk");
    expect(s.getState().conflicts).toEqual([]);
    expect(s.getState().tabs[0]!.content).toBe("merged");
    expect(s.getState().tabs[0]!.dirty).toBe(false);
  });

  it("keeps the conflict when the disk changed again during the merge write", async () => {
    const { store, runtime } = await loadStore();
    const s = store.useStore;
    runtime.externalChecksBusy.add(HTTP);
    s.setState({ tabs: [dirtyTab()], activePath: HTTP, conflicts: [conflict()] });
    apiMock.saveFile.mockResolvedValue({ status: "conflict", disk_content: "disk2" });

    expect(await s.getState().applyMergedContent(HTTP, "merged")).toBe("disk-changed");
    expect(s.getState().conflicts).toHaveLength(1);
    expect(s.getState().conflicts[0]!.diskContent).toBe("disk2");
    expect(s.getState().tabs[0]!.content).toBe("merged");
  });

  it("keeps the merged buffer dirty when the write fails", async () => {
    const { store, runtime } = await loadStore();
    const s = store.useStore;
    runtime.externalChecksBusy.add(HTTP);
    s.setState({ tabs: [dirtyTab()], activePath: HTTP, conflicts: [conflict()] });
    apiMock.saveFile.mockRejectedValueOnce(new Error("disk full"));

    expect(await s.getState().applyMergedContent(HTTP, "merged")).toBe("failed");
    expect(s.getState().conflicts).toEqual([]);
    expect(s.getState().tabs[0]!.content).toBe("merged");
    expect(s.getState().tabs[0]!.dirty).toBe(true);
  });

  it("saves every dirty tab and reports whether all writes succeeded", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    const other = `${ROOT}\b.http`;
    s.setState({
      tabs: [
        makeTab({ dirty: true, content: "a", lastDiskContent: "" }),
        makeTab({
          path: other,
          fileName: "b.http",
          dirty: true,
          content: "b",
          lastDiskContent: "",
        }),
      ],
      activePath: HTTP,
    });
    apiMock.saveFile.mockResolvedValue({ status: "saved" });
    expect(await s.getState().saveAllDirty()).toBe(true);

    apiMock.saveFile.mockRejectedValueOnce(new Error("disk"));
    s.setState({
      tabs: [makeTab({ dirty: true, content: "c", lastDiskContent: "" })],
      activePath: HTTP,
    });
    expect(await s.getState().saveAllDirty()).toBe(false);
  });

  it("flushes before close only when nothing stays dirty or conflicted", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ tabs: [makeTab()], conflicts: [] });
    expect(await s.getState().flushBeforeClose()).toBe(true);

    s.setState({ tabs: [], conflicts: [conflict()] });
    expect(await s.getState().flushBeforeClose()).toBe(false);
  });
});

describe("external change and flush boundaries", () => {
  const dirtyTab = () =>
    makeTab({ dirty: true, content: "edited", mergeBase: "base", lastDiskContent: "base" });

  const conflict = (overrides: Record<string, unknown> = {}) => ({
    path: HTTP,
    fileName: "a.http",
    diskContent: "disk",
    bufferContent: "edited",
    baseContent: "base",
    merged: null,
    mergeUnavailable: true,
    ...overrides,
  });

  it("classifies ignore, adopt, silent reload and conflict", async () => {
    const { store } = await loadStore();
    const s = store.useStore;

    // ignore: disk already matches the snapshot.
    s.setState({ tabs: [makeTab({ content: "same", lastDiskContent: "same" })], activePath: HTTP });
    apiMock.readFile.mockResolvedValue("same");
    s.getState().handleFileChanges([HTTP]);
    await vi.advanceTimersByTimeAsync(0);
    expect(s.getState().conflicts).toHaveLength(0);

    // adopt: the buffer already equals the new disk content.
    s.setState({ tabs: [makeTab({ content: "disk", lastDiskContent: "old" })], conflicts: [] });
    apiMock.readFile.mockResolvedValue("disk");
    s.getState().handleFileChanges([HTTP]);
    await vi.advanceTimersByTimeAsync(0);
    expect(s.getState().tabs[0]!.lastDiskContent).toBe("disk");
    expect(s.getState().tabs[0]!.dirty).toBe(false);

    // silent: a clean tab with no local edits reloads without a prompt.
    s.setState({
      tabs: [makeTab({ content: "base", mergeBase: "base", lastDiskContent: "old" })],
      conflicts: [],
    });
    apiMock.readFile.mockResolvedValue("new disk");
    apiMock.openFile.mockResolvedValue(openedFile(HTTP));
    s.getState().handleFileChanges([HTTP]);
    await vi.advanceTimersByTimeAsync(0);
    expect(s.getState().tabs[0]!.content).toBe("### a\nGET http://x/\n");

    // conflict: a dirty buffer that differs from the base and the disk.
    s.setState({ tabs: [dirtyTab()], conflicts: [] });
    apiMock.readFile.mockResolvedValue("disk");
    s.getState().handleFileChanges([HTTP]);
    await vi.advanceTimersByTimeAsync(0);
    expect(s.getState().conflicts).toHaveLength(1);
  });

  it("refreshes env and headers metadata on a silent external change", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    const envPath = `${ROOT}\\http-client.env.json`;
    const headersPath = `${ROOT}\\.headers.yml`;

    s.setState({
      tabs: [
        makeTab({ environments: [] }),
        makeTab({
          path: envPath,
          fileName: "http-client.env.json",
          kind: "env",
          content: "base",
          mergeBase: "base",
          lastDiskContent: "old",
        }),
      ],
      activePath: envPath,
    });
    apiMock.readFile.mockResolvedValue("new");
    apiMock.openFile.mockImplementation(async (path: string) => ({
      ...openedFile(path),
      environments: ["dev"],
      active_environment: null,
    }));
    s.getState().handleFileChanges([envPath]);
    await vi.advanceTimersByTimeAsync(250);
    expect(s.getState().tabs[0]!.environments).toEqual(["dev"]);

    s.setState({
      tabs: [
        makeTab(),
        makeTab({
          path: headersPath,
          fileName: ".headers.yml",
          kind: "headers",
          content: "base",
          mergeBase: "base",
          lastDiskContent: "old",
        }),
      ],
      activePath: headersPath,
      conflicts: [],
    });
    apiMock.previewInheritedHeaders.mockResolvedValue({ blocks: [], warning: null });
    s.getState().handleFileChanges([headersPath]);
    await vi.advanceTimersByTimeAsync(250);
    expect(s.getState().tabs[1]!.content).toBe("new");
    expect(apiMock.previewInheritedHeaders).toHaveBeenCalledWith(HTTP, "", null);
  });

  it("keeps the reloaded content when metadata refresh fails or the tab closes", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});

    s.setState({
      tabs: [makeTab({ content: "base", mergeBase: "base", lastDiskContent: "old" })],
      activePath: HTTP,
    });
    apiMock.readFile.mockResolvedValue("new disk");
    apiMock.openFile.mockRejectedValue(new Error("metadata down"));
    s.getState().handleFileChanges([HTTP]);
    await vi.advanceTimersByTimeAsync(0);
    expect(s.getState().tabs[0]!.content).toBe("new disk");
    expect(warn).toHaveBeenCalled();

    s.setState({
      tabs: [makeTab({ content: "base", mergeBase: "base", lastDiskContent: "old" })],
      activePath: HTTP,
    });
    apiMock.openFile.mockImplementation(async () => {
      s.setState({ tabs: [] });
      return openedFile(HTTP);
    });
    s.getState().handleFileChanges([HTTP]);
    await vi.advanceTimersByTimeAsync(0);
    expect(s.getState().tabs).toEqual([]);
    warn.mockRestore();
  });

  it("waits for an in-flight save and rechecks after it", async () => {
    const { store, runtime } = await loadStore();
    const s = store.useStore;
    s.setState({ tabs: [makeTab({ content: "same", lastDiskContent: "same" })], activePath: HTTP });
    apiMock.readFile.mockResolvedValue("same");

    let release: (() => void) | null = null;
    const pending = new Promise<"saved">((resolve) => {
      release = () => resolve("saved");
    });
    runtime.inFlightSaves.set(HTTP, pending);
    s.getState().handleFileChanges([HTTP]);
    await vi.advanceTimersByTimeAsync(0);
    expect(apiMock.readFile).not.toHaveBeenCalled();

    release!();
    await pending;
    await vi.advanceTimersByTimeAsync(0);
    expect(apiMock.readFile).toHaveBeenCalledWith(HTTP);

    // Tab closed while the save was running: no disk read.
    runtime.inFlightSaves.set(HTTP, pending);
    apiMock.readFile.mockClear();
    const releaseAgain = new Promise<"saved">((resolve) => {
      release = () => resolve("saved");
    });
    runtime.inFlightSaves.set(HTTP, releaseAgain);
    s.getState().handleFileChanges([HTTP]);
    await vi.advanceTimersByTimeAsync(0);
    release!();
    s.setState({ tabs: [] });
    await releaseAgain;
    await vi.advanceTimersByTimeAsync(0);
    expect(apiMock.readFile).not.toHaveBeenCalled();
    runtime.inFlightSaves.delete(HTTP);
  });

  it("skips a tab that becomes blocked after the disk read", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({ tabs: [makeTab({ content: "base", lastDiskContent: "old" })], activePath: HTTP });
    apiMock.readFile.mockImplementation(async () => {
      s.setState({ conflicts: [conflict()] });
      return "new";
    });

    s.getState().handleFileChanges([HTTP]);
    await vi.advanceTimersByTimeAsync(0);

    expect(s.getState().tabs[0]!.content).toBe("base");
    expect(s.getState().conflicts).toHaveLength(1);
  });

  it("checks every tab and treats a tab closed during the write as saved", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    const other = `${ROOT}\\b.http`;
    s.setState({
      tabs: [
        makeTab({ lastDiskContent: "x" }),
        makeTab({ path: other, fileName: "b.http", lastDiskContent: "x" }),
      ],
      activePath: HTTP,
    });
    apiMock.readFile.mockResolvedValue("x");
    s.getState().checkExternalTabs();
    await vi.advanceTimersByTimeAsync(0);
    expect(apiMock.readFile).toHaveBeenCalledWith(HTTP);

    s.setState({
      tabs: [makeTab({ dirty: true, content: "a", lastDiskContent: "" })],
      activePath: HTTP,
    });
    apiMock.saveFile.mockImplementation(async () => {
      s.setState({ tabs: [] });
      return { status: "saved" };
    });
    expect(await s.getState().saveAllDirty()).toBe(true);
  });

  it("shares one closing flush and retries while edits keep landing", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    s.setState({
      tabs: [makeTab({ dirty: true, content: "a", lastDiskContent: "" })],
      activePath: HTTP,
    });
    let release: (() => void) | null = null;
    apiMock.saveFile.mockImplementation(
      () =>
        new Promise((resolve) => {
          release = () => resolve({ status: "saved" });
        }),
    );

    const first = s.getState().flushBeforeClose();
    const second = s.getState().flushBeforeClose();
    await vi.advanceTimersByTimeAsync(0);
    expect(apiMock.saveFile).toHaveBeenCalledTimes(1);
    release!();
    expect(await first).toBe(true);
    expect(await second).toBe(true);

    // Edits kept arriving during each write: the loop retries three times.
    const { store: store2 } = await loadStore();
    const s2 = store2.useStore;
    s2.setState({
      tabs: [makeTab({ dirty: true, content: "a", lastDiskContent: "" })],
      activePath: HTTP,
    });
    apiMock.saveFile.mockImplementation(async () => {
      s2.setState({
        tabs: s2.getState().tabs.map((tab) => ({ ...tab, content: `${tab.content}x` })),
      });
      return { status: "saved" };
    });
    expect(await s2.getState().flushBeforeClose()).toBe(false);
    expect(apiMock.saveFile).toHaveBeenCalledTimes(4);
  });

  it("guards reloads, keeps and merges against missing state", async () => {
    const { store, runtime } = await loadStore();
    const s = store.useStore;
    runtime.externalChecksBusy.add(HTTP);

    // Reloading a conflict that no longer exists is a no-op.
    s.setState({ tabs: [dirtyTab()], activePath: HTTP, conflicts: [] });
    await s.getState().resolveConflictReload(HTTP);
    expect(s.getState().tabs[0]!.content).toBe("edited");

    // A conflict whose tab is gone is dropped.
    s.setState({ tabs: [], conflicts: [conflict()] });
    await s.getState().resolveConflictReload(HTTP);
    expect(s.getState().conflicts).toEqual([]);

    // A deleted disk version cannot be reloaded.
    s.setState({ tabs: [dirtyTab()], conflicts: [conflict({ diskContent: null })] });
    await s.getState().resolveConflictReload(HTTP);
    expect(s.getState().conflicts).toEqual([]);
    expect(s.getState().tabs[0]!.content).toBe("edited");

    // Keeping a conflict that no longer exists is a no-op.
    s.getState().resolveConflictKeep(HTTP);
    expect(s.getState().tabs[0]!.content).toBe("edited");

    // A merge that lands after the tab closed keeps the conflict.
    s.setState({ tabs: [dirtyTab()], conflicts: [conflict()] });
    apiMock.saveFile.mockImplementation(async () => {
      s.setState({ tabs: [] });
      return { status: "conflict", disk_content: "disk2" };
    });
    expect(await s.getState().applyMergedContent(HTTP, "merged")).toBe("disk-changed");
    expect(s.getState().conflicts).toHaveLength(1);

    // A headers merge schedules a rule-preview refresh.
    const headersPath = `${ROOT}\\.headers.yml`;
    s.setState({
      tabs: [
        makeTab(),
        makeTab({
          path: headersPath,
          fileName: ".headers.yml",
          kind: "headers",
          dirty: true,
          content: "edited",
          mergeBase: "base",
          lastDiskContent: "base",
        }),
      ],
      activePath: HTTP,
      conflicts: [conflict({ path: headersPath, fileName: ".headers.yml" })],
    });
    apiMock.saveFile.mockResolvedValue({ status: "saved" });
    apiMock.readFile.mockResolvedValue("merged");
    apiMock.previewInheritedHeaders.mockResolvedValue({ blocks: [], warning: null });
    expect(await s.getState().applyMergedContent(headersPath, "merged")).toBe("applied");
    await vi.advanceTimersByTimeAsync(250);
    expect(apiMock.previewInheritedHeaders).toHaveBeenCalledWith(HTTP, "", null);
  });
  it("skips recently deleted paths, missing tabs, and unreadable disk checks", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    const { markRecentlyDeleted, clearRecentlyDeleted } = await import("./store/runtime");
    s.setState({ tabs: [makeTab()], activePath: HTTP });
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});

    markRecentlyDeleted([HTTP]);
    s.getState().handleFileChanges([HTTP, `${ROOT}\\ghost.http`]);
    s.getState().checkExternalTabs();
    await vi.advanceTimersByTimeAsync(0);
    expect(apiMock.readFile).not.toHaveBeenCalled();
    clearRecentlyDeleted([HTTP]);

    apiMock.readFile.mockRejectedValue(new Error("locked"));
    s.getState().handleFileChanges([HTTP]);
    await vi.advanceTimersByTimeAsync(0);
    expect(warn).toHaveBeenCalled();
    expect(s.getState().tabs[0]!.lastDiskContent).toBe("");

    // Tab closed while the disk read was in flight.
    apiMock.readFile.mockImplementation(async () => {
      s.setState({ tabs: [] });
      return "new";
    });
    s.setState({ tabs: [makeTab({ lastDiskContent: "old" })], activePath: HTTP });
    s.getState().handleFileChanges([HTTP]);
    await vi.advanceTimersByTimeAsync(0);
    expect(s.getState().tabs).toEqual([]);
    warn.mockRestore();
  });

  it("skips clean tabs and closes out a conflict when the tab vanishes mid-write", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    const other = `${ROOT}\\b.http`;
    s.setState({
      tabs: [
        makeTab({ dirty: true, content: "a", lastDiskContent: "" }),
        makeTab({ path: other, fileName: "b.http" }),
      ],
      activePath: HTTP,
    });
    apiMock.saveFile.mockResolvedValue({ status: "saved" });
    expect(await s.getState().saveAllDirty()).toBe(true);
    expect(apiMock.saveFile).toHaveBeenCalledTimes(1);

    s.setState({
      tabs: [makeTab({ dirty: true, content: "a", lastDiskContent: "" })],
      activePath: HTTP,
      conflicts: [],
    });
    apiMock.saveFile.mockImplementation(async () => {
      s.setState({ tabs: [] });
      return { status: "conflict", disk_content: "disk" };
    });
    await s.getState().save();
    expect(s.getState().conflicts).toEqual([]);
  });

  it("refreshes header rules after saving a headers tab", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    const headersPath = `${ROOT}\\.headers.yml`;
    s.setState({
      tabs: [
        makeTab(),
        makeTab({
          path: headersPath,
          fileName: ".headers.yml",
          kind: "headers",
          dirty: true,
          content: "X-A: 1\n",
          lastDiskContent: "",
        }),
      ],
      activePath: headersPath,
    });
    apiMock.saveFile.mockResolvedValue({ status: "saved" });
    apiMock.previewInheritedHeaders.mockResolvedValue({ blocks: [], warning: null });

    await s.getState().save();
    await vi.advanceTimersByTimeAsync(250);

    expect(s.getState().tabs[1]!.dirty).toBe(false);
    expect(apiMock.previewInheritedHeaders).toHaveBeenCalledWith(HTTP, "", null);
  });

  it("checks one tab on demand and reconciles the newly active tab", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    const other = `${ROOT}\\b.http`;
    tauriState.tauri = true;
    s.setState({
      tabs: [
        makeTab({ content: "base", mergeBase: "base", lastDiskContent: "old" }),
        makeTab({
          path: other,
          fileName: "b.http",
          content: "base",
          mergeBase: "base",
          lastDiskContent: "old",
        }),
      ],
      activePath: HTTP,
    });
    apiMock.readFile.mockResolvedValue("new disk");
    apiMock.openFile.mockResolvedValue(openedFile(HTTP));

    // The initial activation reconciles the first tab; start clean from there.
    await vi.advanceTimersByTimeAsync(0);
    apiMock.readFile.mockClear();

    // Switching tabs reads only the newly active file and reloads it.
    s.getState().activateTab(other);
    await vi.advanceTimersByTimeAsync(0);

    expect(apiMock.readFile).toHaveBeenCalledWith(other);
    expect(apiMock.readFile).not.toHaveBeenCalledWith(HTTP);
    expect(s.getState().tabs[1]!.content).toBe("### a\nGET http://x/\n");

    // The single-tab check is exposed for focus/activation fallbacks.
    apiMock.readFile.mockClear();
    s.getState().checkExternalTab(HTTP);
    await vi.advanceTimersByTimeAsync(0);
    expect(apiMock.readFile).toHaveBeenCalledWith(HTTP);
  });
});

describe("new file actions", () => {
  it("rejects an invalid new-file name before touching disk", async () => {
    const { store } = await loadStore();
    const s = store.useStore;

    const failure = await s.getState().createNewFile("http", ROOT, "../escape");
    expect(failure).toEqual(expect.any(String));
    expect(apiMock.createFile).not.toHaveBeenCalled();
  });

  it("creates an .http file with its template, rescans and opens it", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    const created = "C:/ws/new.http";
    s.setState({ workspaceRoots: [ROOT] });
    apiMock.createFile.mockResolvedValue(undefined);
    apiMock.scanWorkspace.mockResolvedValue([]);
    apiMock.openFile.mockResolvedValue(openedFile(created));

    expect(await s.getState().createNewFile("http", ROOT, "new")).toBeNull();
    expect(apiMock.createFile).toHaveBeenCalledWith(
      expect.stringMatching(/new\.http$/),
      expect.stringContaining("### New request"),
    );
    expect(apiMock.scanWorkspace).toHaveBeenCalled();
    expect(apiMock.openFile).toHaveBeenCalledWith(expect.stringMatching(/new\.http$/));
  });

  it("refuses a second header-rule file in the same directory", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    apiMock.readFile.mockImplementation(async (path: string) =>
      path.endsWith(".headers.yml") ? "headers: {}" : null,
    );

    const failure = await s.getState().createNewFile("headers", ROOT, ".headers.json");
    expect(failure).toContain(".headers.yml");
    expect(apiMock.createFile).not.toHaveBeenCalled();
  });

  it("reports a backend create failure", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    apiMock.createFile.mockRejectedValueOnce(new Error("file already exists"));

    expect(await s.getState().createNewFile("http", ROOT, "dup")).toContain("file already exists");
  });

  it("creates a .http file from imported content and opens it", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    const created = "C:/ws/imported.http";
    apiMock.createFile.mockResolvedValue(undefined);
    apiMock.scanWorkspace.mockResolvedValue([]);
    apiMock.openFile.mockResolvedValue(openedFile(created));

    expect(
      await s.getState().createHttpFileWithContent(ROOT, "imported", "GET http://x/\n"),
    ).toBeNull();
    expect(apiMock.createFile).toHaveBeenCalledWith(
      expect.stringMatching(/imported\.http$/),
      "GET http://x/\n",
    );
    expect(apiMock.openFile).toHaveBeenCalledWith(expect.stringMatching(/imported\.http$/));
  });

  it("opens an existing environment file instead of failing on the second click", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    const envPath = "C:/ws/http-client.env.json";
    apiMock.createFile.mockRejectedValueOnce(new Error("file already exists"));
    apiMock.openFile.mockResolvedValue(openedFile(envPath));
    apiMock.scanWorkspace.mockResolvedValue([]);

    await s.getState().newEnvironmentFile(ROOT);
    expect(apiMock.openFile).toHaveBeenCalledWith(expect.stringMatching(/http-client\.env\.json$/));
  });

  it("opens a picked file and ignores a cancelled picker", async () => {
    const { store } = await loadStore();
    const s = store.useStore;
    apiMock.pickFile.mockResolvedValueOnce(null);
    await s.getState().openFilePicker();
    expect(apiMock.openFile).not.toHaveBeenCalled();

    const picked = `${ROOT}\picked.http`;
    apiMock.pickFile.mockResolvedValueOnce(picked);
    apiMock.openFile.mockResolvedValue(openedFile(picked));
    await s.getState().openFilePicker();
    expect(apiMock.openFile).toHaveBeenCalledWith(picked);
  });
});
