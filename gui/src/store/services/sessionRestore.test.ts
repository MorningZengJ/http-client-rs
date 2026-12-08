// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";

import { restoreSession, type SessionRestoreDeps } from "./sessionRestore";
import { LS_ACTIVE, LS_LAST_FILE, LS_ROOTS, LS_TABS } from "../storageKeys";
import type { AppState } from "../types";

const { apiMock, notifyMock, applySkinMock, applyLanguageMock, rememberLocaleMock } = vi.hoisted(
  () => ({
    apiMock: {
      getSettings: vi.fn(),
      systemLocale: vi.fn(),
      loadHistory: vi.fn(),
      migrateWorkspaceRoots: vi.fn(),
    },
    notifyMock: vi.fn(),
    applySkinMock: vi.fn(),
    applyLanguageMock: vi.fn(),
    rememberLocaleMock: vi.fn(),
  }),
);

vi.mock("../../api", () => ({ api: apiMock }));
vi.mock("../../editor/themeBridge", () => ({ applyThemeSafely: vi.fn() }));
vi.mock("../../skins", () => ({ applySkin: applySkinMock }));
vi.mock("../../notifications", () => ({ notify: notifyMock }));
vi.mock("../../i18n", () => ({
  default: { t: (key: string) => key, language: "en" },
  applyLanguage: applyLanguageMock,
  rememberSystemLocale: rememberLocaleMock,
}));
vi.mock("../../historyFile", () => ({
  decodeHistoryFile: (raw: string) => JSON.parse(raw),
}));

interface FakeState extends Partial<AppState> {
  openPath: (path: string) => Promise<void>;
}

function deps() {
  const state: FakeState = {
    tabs: [],
    history: [],
    settings: null,
    activePath: null,
    workspaceRoots: [],
    openPath: vi.fn(async (path: string) => {
      state.tabs = [...(state.tabs ?? []), { path } as never];
    }),
  };
  const set = vi.fn((patch: Partial<AppState>) => Object.assign(state, patch));
  const get = () => state as unknown as AppState;
  const applyRoots = vi.fn((roots: string[]) => {
    state.workspaceRoots = roots;
  });
  const rescan = vi.fn(async () => {});
  const persistTabs = vi.fn();
  const value: SessionRestoreDeps = { set, get, applyRoots, rescan, persistTabs };
  return {
    state,
    ...value,
    applyRootsMock: applyRoots,
    rescanMock: rescan,
    persistTabsMock: persistTabs,
  };
}

beforeEach(() => {
  localStorage.clear();
  apiMock.getSettings.mockReset();
  apiMock.systemLocale.mockReset();
  apiMock.loadHistory.mockReset();
  apiMock.migrateWorkspaceRoots.mockReset();
  notifyMock.mockReset();
  applySkinMock.mockReset();
  applyLanguageMock.mockReset();
  rememberLocaleMock.mockReset();
});

describe("restoreSession", () => {
  it("restores settings, history, roots and tabs", async () => {
    apiMock.getSettings.mockResolvedValue({
      skin: "console",
      language: "en",
      workspace_roots: ["C:/ws"],
    });
    apiMock.loadHistory.mockResolvedValue(JSON.stringify([{ id: "h1" }]));
    localStorage.setItem(LS_TABS, JSON.stringify(["C:/ws/a.http", "C:/ws/b.http"]));
    localStorage.setItem(LS_ACTIVE, "C:/ws/a.http");

    const d = deps();
    await restoreSession(d);

    expect(d.state.settings).toMatchObject({ skin: "console" });
    expect(d.state.history).toEqual([{ id: "h1" }]);
    expect(d.state.selectedHistoryId).toBe("h1");
    expect(applySkinMock).toHaveBeenCalledWith("console");
    expect(d.applyRootsMock).toHaveBeenCalledWith(["C:/ws"]);
    expect(d.rescanMock).toHaveBeenCalledTimes(1);
    expect(d.state.tabs?.map((tab) => tab.path)).toEqual(["C:/ws/a.http", "C:/ws/b.http"]);
    expect(d.state.activePath).toBe("C:/ws/a.http");
    expect(d.persistTabsMock).toHaveBeenCalledTimes(1);
  });

  it("continues when settings fail and falls back to the webview defaults", async () => {
    apiMock.getSettings.mockRejectedValue(new Error("boom"));
    apiMock.loadHistory.mockResolvedValue("[]");

    const d = deps();
    await restoreSession(d);

    expect(d.state.settings).toBeNull();
    expect(d.state.history).toEqual([]);
    expect(d.applyRootsMock).toHaveBeenCalledWith([]);
    expect(d.rescanMock).not.toHaveBeenCalled();
  });

  it("degrades to empty history and notifies when the history file is unreadable", async () => {
    apiMock.getSettings.mockResolvedValue({ skin: "console", language: "en", workspace_roots: [] });
    apiMock.loadHistory.mockRejectedValue(new Error("corrupt"));

    const d = deps();
    await restoreSession(d);

    expect(d.state.history).toEqual([]);
    expect(d.state.selectedHistoryId).toBeNull();
    expect(notifyMock).toHaveBeenCalledWith(
      expect.objectContaining({ level: "error", detail: "Error: corrupt" }),
    );
  });

  it("adopts the legacy localStorage roots exactly once", async () => {
    apiMock.getSettings.mockResolvedValue({ skin: "console", language: "en", workspace_roots: [] });
    apiMock.loadHistory.mockResolvedValue("[]");
    apiMock.migrateWorkspaceRoots.mockResolvedValue(["C:/adopted"]);
    localStorage.setItem(LS_ROOTS, JSON.stringify(["C:/old", 7, "C:/old2"]));

    const d = deps();
    await restoreSession(d);

    expect(apiMock.migrateWorkspaceRoots).toHaveBeenCalledWith(["C:/old", "C:/old2"]);
    expect(d.applyRootsMock).toHaveBeenCalledWith(["C:/adopted"]);
    expect(localStorage.getItem(LS_ROOTS)).toBeNull();
  });

  it("drops the legacy roots key when the backend already owns roots", async () => {
    apiMock.getSettings.mockResolvedValue({
      skin: "console",
      language: "en",
      workspace_roots: ["C:/backend"],
    });
    apiMock.loadHistory.mockResolvedValue("[]");
    localStorage.setItem(LS_ROOTS, JSON.stringify(["C:/legacy"]));

    const d = deps();
    await restoreSession(d);

    expect(apiMock.migrateWorkspaceRoots).not.toHaveBeenCalled();
    expect(d.applyRootsMock).toHaveBeenCalledWith(["C:/backend"]);
    expect(localStorage.getItem(LS_ROOTS)).toBeNull();
  });

  it("falls back to the last opened file when no tab list is stored", async () => {
    apiMock.getSettings.mockResolvedValue({ skin: "console", language: "en", workspace_roots: [] });
    apiMock.loadHistory.mockResolvedValue("[]");
    localStorage.setItem(LS_LAST_FILE, "C:/ws/last.http");

    const d = deps();
    await restoreSession(d);

    expect(d.state.tabs?.map((tab) => tab.path)).toEqual(["C:/ws/last.http"]);
    expect(d.state.activePath).toBe("C:/ws/last.http");
  });

  it("ignores corrupt localStorage entries without throwing", async () => {
    apiMock.getSettings.mockResolvedValue({ skin: "console", language: "en", workspace_roots: [] });
    apiMock.loadHistory.mockResolvedValue("[]");
    localStorage.setItem(LS_ROOTS, "{not json");

    const d = deps();
    await expect(restoreSession(d)).resolves.toBeUndefined();
    expect(d.applyRootsMock).not.toHaveBeenCalled();
  });
});
