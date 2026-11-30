import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

// The bridge persists to localStorage; stub it before the dynamic import.
const storage = new Map<string, string>();
vi.stubGlobal("localStorage", {
  getItem: (k: string) => storage.get(k) ?? null,
  setItem: (k: string, v: string) => {
    storage.set(k, v);
  },
  removeItem: (k: string) => {
    storage.delete(k);
  },
});

import type { WorkspaceApi } from "./workspaceBridge";

const {
  workspaceBridge,
  setWorkspaceRef,
  setBootstrapping,
  isBootstrapping,
  loadPersistedModel,
  schedulePersist,
} = await import("./workspaceBridge");
import {
  SETTINGS_TAB_ID,
  buildDefaultModel,
} from "./workspaceModel";

/** Minimal imperative handle recording every call. */
interface MockApi {
  addTab: ReturnType<typeof vi.fn>;
  closeTab: ReturnType<typeof vi.fn>;
  closeTabset: ReturnType<typeof vi.fn>;
  moveTab: ReturnType<typeof vi.fn>;
  selectTab: ReturnType<typeof vi.fn>;
  floatTab: ReturnType<typeof vi.fn>;
  getActiveTabsetId: ReturnType<typeof vi.fn>;
  getModel: ReturnType<typeof vi.fn>;
  setModel: ReturnType<typeof vi.fn>;
  calls: { method: string; args: unknown[] }[];
}

function mockApi(): MockApi {
  const calls: { method: string; args: unknown[] }[] = [];
  const record =
    (method: string) =>
    (...args: unknown[]) => {
      calls.push({ method, args });
    };
  return {
    addTab: vi.fn(record("addTab")),
    closeTab: vi.fn(record("closeTab")),
    closeTabset: vi.fn(record("closeTabset")),
    moveTab: vi.fn(record("moveTab")),
    selectTab: vi.fn(record("selectTab")),
    floatTab: vi.fn(record("floatTab")),
    getActiveTabsetId: vi.fn(record("getActiveTabsetId")),
    getModel: vi.fn(record("getModel")),
    setModel: vi.fn(record("setModel")),
    calls,
  };
}

function callsOf(api: ReturnType<typeof mockApi>, method: string) {
  return api.calls.filter((c) => c.method === method);
}

beforeEach(() => {
  storage.clear();
  setBootstrapping(false);
  setWorkspaceRef(null);
});

describe("workspaceBridge", () => {
  it("is a safe no-op before the host injects a handle", () => {
    expect(workspaceBridge.getActiveTabsetId()).toBeNull();
    expect(workspaceBridge.getModel()).toBeNull();
    expect(() => workspaceBridge.addTab("/a.http")).not.toThrow();
    expect(() => workspaceBridge.closeTab("/a.http")).not.toThrow();
    expect(() => workspaceBridge.addSettingsTab("Settings")).not.toThrow();
  });

  it("adds a file tab with the path as id and selects it by default", () => {
    const api = mockApi();
    api.getActiveTabsetId.mockReturnValue("tabset-1");
    setWorkspaceRef(api as unknown as WorkspaceApi);

    workspaceBridge.addTab("/a.http", "a.http");

    const [tab, options] = callsOf(api, "addTab")[0]!.args;
    expect(tab).toEqual({
      id: "/a.http",
      title: "a.http",
      data: { kind: "file", path: "/a.http" },
    });
    expect(options).toEqual({ tabsetId: "tabset-1" });
  });

  it("falls back to the root tabset when no tabset is active", () => {
    const api = mockApi();
    api.getActiveTabsetId.mockReturnValue(undefined);
    api.getModel.mockReturnValue(buildDefaultModel([], null));
    setWorkspaceRef(api as unknown as WorkspaceApi);

    workspaceBridge.addTab("/a.http");

    expect(callsOf(api, "addTab")[0]!.args[1]).toEqual({ tabsetId: "root" });
  });

  it("suppresses addTab during startup bootstrapping", () => {
    const api = mockApi();
    setWorkspaceRef(api as unknown as WorkspaceApi);
    setBootstrapping(true);

    workspaceBridge.addTab("/a.http");
    expect(callsOf(api, "addTab")).toHaveLength(0);

    setBootstrapping(false);
    workspaceBridge.addTab("/a.http");
    expect(callsOf(api, "addTab")).toHaveLength(1);
    expect(isBootstrapping()).toBe(false);
  });

  it("adds the Settings tab and selects it", () => {
    const api = mockApi();
    api.getActiveTabsetId.mockReturnValue("tabset-1");
    api.getModel.mockReturnValue(buildDefaultModel([], null));
    setWorkspaceRef(api as unknown as WorkspaceApi);

    workspaceBridge.addSettingsTab("Settings");

    const [tab] = callsOf(api, "addTab")[0]!.args;
    expect(tab).toEqual({
      id: SETTINGS_TAB_ID,
      title: "Settings",
      data: { kind: "settings" },
    });
    expect(callsOf(api, "selectTab")[0]!.args[0]).toBe(SETTINGS_TAB_ID);
  });

  it("focuses the existing Settings tab instead of adding a second one", () => {
    const api = mockApi();
    const model = buildDefaultModel(["/a.http"], "/a.http");
    model.root.type === "tabset" &&
      model.root.tabs.push({
        id: SETTINGS_TAB_ID,
        title: "Settings",
        data: { kind: "settings" },
      });
    api.getModel.mockReturnValue(model);
    setWorkspaceRef(api as unknown as WorkspaceApi);

    workspaceBridge.addSettingsTab("Settings");

    expect(callsOf(api, "addTab")).toHaveLength(0);
    expect(callsOf(api, "selectTab")[0]!.args[0]).toBe(SETTINGS_TAB_ID);
  });

  it("routes split/move/close/float commands to the handle", () => {
    const api = mockApi();
    setWorkspaceRef(api as unknown as WorkspaceApi);

    workspaceBridge.splitActiveTab("/a.http", "right", "tabset-1");
    expect(callsOf(api, "moveTab")[0]!.args).toEqual([
      "/a.http",
      { region: "right", tabsetId: "tabset-1" },
    ]);

    workspaceBridge.moveTab("/a.http", { region: "center", tabsetId: "t2" });
    expect(callsOf(api, "moveTab")[1]!.args).toEqual([
      "/a.http",
      { region: "center", tabsetId: "t2" },
    ]);

    workspaceBridge.closeTab("/a.http");
    expect(callsOf(api, "closeTab")[0]!.args).toEqual(["/a.http"]);

    workspaceBridge.closeTabset("t2");
    expect(callsOf(api, "closeTabset")[0]!.args).toEqual(["t2"]);

    workspaceBridge.selectTab("/a.http");
    expect(callsOf(api, "selectTab")[0]!.args).toEqual(["/a.http"]);

    workspaceBridge.floatTab("/a.http");
    expect(callsOf(api, "floatTab")[0]!.args).toEqual(["/a.http"]);
  });

  it("exposes the active tabset and model from the handle", () => {
    const api = mockApi();
    api.getActiveTabsetId.mockReturnValue("tabset-9");
    api.getModel.mockReturnValue(buildDefaultModel(["/a.http"], "/a.http"));
    setWorkspaceRef(api as unknown as WorkspaceApi);

    expect(workspaceBridge.getActiveTabsetId()).toBe("tabset-9");
    expect(workspaceBridge.getModel()?.root.type).toBe("tabset");
  });

  describe("persistence", () => {
    beforeEach(() => {
      vi.useFakeTimers();
    });
    afterEach(() => {
      vi.useRealTimers();
    });

    it("reads the persisted model and writes it debounced", () => {
      storage.set("httpc.workspace", '{"version":1}');
      expect(loadPersistedModel()).toBe('{"version":1}');

      const api = mockApi();
      setWorkspaceRef(api as unknown as WorkspaceApi);
      const model = buildDefaultModel(["/a.http"], "/a.http");
      schedulePersist(model);
      expect(storage.get("httpc.workspace")).toBe('{"version":1}');

      vi.advanceTimersByTime(300);
      expect(storage.get("httpc.workspace")).toBe(
        JSON.stringify(model),
      );
    });

    it("returns null when nothing is persisted", () => {
      expect(loadPersistedModel()).toBeNull();
    });
  });
});
