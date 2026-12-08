import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const { storeState, effectiveProxy } = vi.hoisted(() => ({
  storeState: {
    settings: null as Record<string, unknown> | null,
    offline: false,
    saveAllDirty: async () => true,
  },
  effectiveProxy: vi.fn(async (): Promise<string | null> => null),
}));

vi.mock("@tauri-apps/api/app", () => ({
  getVersion: vi.fn(async () => "0.1.0"),
}));
vi.mock("@tauri-apps/api/core", () => ({
  isTauri: vi.fn(() => true),
}));
vi.mock("@tauri-apps/plugin-updater", () => ({
  check: vi.fn(),
}));
vi.mock("@tauri-apps/plugin-process", () => ({
  relaunch: vi.fn(async () => {}),
}));
vi.mock("./store", () => ({
  useStore: { getState: () => storeState },
}));
vi.mock("./api", () => ({
  api: { effectiveProxy },
}));
vi.mock("./devMockGate", () => ({
  isMockRequested: () => false,
}));
vi.mock("./i18n", () => ({
  default: { t: (key: string) => key },
  DEFAULT_LANGUAGE: "en",
}));

import { getVersion } from "@tauri-apps/api/app";
import { isTauri } from "@tauri-apps/api/core";
import { relaunch } from "@tauri-apps/plugin-process";
import { check } from "@tauri-apps/plugin-updater";
import { resolveUpdateNotes, useUpdates, type UpdateInfo } from "./updates";

interface MockUpdate {
  currentVersion: string;
  version: string;
  date: string;
  body: string;
  rawJson: Record<string, unknown>;
  download: ReturnType<typeof vi.fn>;
  install: ReturnType<typeof vi.fn>;
  close: ReturnType<typeof vi.fn>;
}

function makeUpdate(overrides: Partial<MockUpdate> = {}): MockUpdate {
  return {
    currentVersion: "0.1.0",
    version: "0.2.0",
    date: "2026-11-27T00:00:00Z",
    body: "release notes",
    rawJson: {},
    download: vi.fn(async (onEvent?: (event: unknown) => void) => {
      onEvent?.({ event: "Started", data: { contentLength: 100 } });
      onEvent?.({ event: "Progress", data: { chunkLength: 40 } });
      onEvent?.({ event: "Progress", data: { chunkLength: 60 } });
    }),
    install: vi.fn(async () => {}),
    close: vi.fn(async () => {}),
    ...overrides,
  };
}

const baseSettings = () => ({
  auto_check_updates: true,
  auto_download_updates: false,
  proxy: { mode: "system" },
});

let storage: Map<string, string>;

beforeEach(async () => {
  vi.resetAllMocks();
  storage = new Map();
  vi.stubGlobal("localStorage", {
    getItem: (key: string) => storage.get(key) ?? null,
    setItem: (key: string, value: string) => storage.set(key, value),
    removeItem: (key: string) => storage.delete(key),
  });
  vi.stubGlobal("navigator", { onLine: true });
  vi.stubEnv("DEV", false);
  vi.mocked(isTauri).mockReturnValue(true);
  vi.mocked(getVersion).mockResolvedValue("0.1.0");
  vi.mocked(check).mockResolvedValue(null);
  vi.mocked(relaunch).mockResolvedValue();
  effectiveProxy.mockResolvedValue(null);
  storeState.settings = baseSettings();
  storeState.offline = false;
  storeState.saveAllDirty = async () => true;
  await useUpdates.getState().reset();
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.unstubAllEnvs();
});

describe("update store", () => {
  it("initializes current version and the persisted skipped version", async () => {
    storage.set("httpc.skippedUpdateVersion", "0.2.0");
    await useUpdates.getState().init();
    expect(useUpdates.getState().currentVersion).toBe("0.1.0");
    expect(useUpdates.getState().skippedVersion).toBe("0.2.0");
  });

  it("does not auto-check when the setting is off, but manual checks still work", async () => {
    storeState.settings = {
      ...baseSettings(),
      auto_check_updates: false,
    };
    vi.mocked(check).mockResolvedValue(null);
    await useUpdates.getState().autoCheck("startup");
    expect(check).not.toHaveBeenCalled();

    await useUpdates.getState().checkNow();
    expect(check).toHaveBeenCalledTimes(1);
  });

  it("skips automatic checks in development, while manual checks run", async () => {
    vi.stubEnv("DEV", true);
    vi.mocked(check).mockResolvedValue(null);
    await useUpdates.getState().autoCheck("startup");
    expect(check).not.toHaveBeenCalled();

    await useUpdates.getState().checkNow();
    expect(check).toHaveBeenCalledTimes(1);
  });

  it("reports up-to-date when the endpoint has no newer release", async () => {
    vi.mocked(check).mockResolvedValue(null);
    await useUpdates.getState().checkNow();
    expect(useUpdates.getState().phase).toBe("up-to-date");
    expect(useUpdates.getState().info).toBeNull();
  });

  it("enters available without auto-downloading when the switch is off", async () => {
    const update = makeUpdate();
    vi.mocked(check).mockResolvedValue(update as never);

    await useUpdates.getState().checkNow();
    const state = useUpdates.getState();
    expect(state.phase).toBe("available");
    expect(state.info).toEqual({
      version: "0.2.0",
      currentVersion: "0.1.0",
      date: "2026-11-27T00:00:00Z",
      body: "release notes",
      bodyI18n: null,
    });
    expect(update.download).not.toHaveBeenCalled();
  });

  it("keeps per-language release notes from rawJson", async () => {
    const update = makeUpdate({
      body: "English fallback",
      rawJson: {
        notes_i18n: { en: "English fallback", "zh-CN": "中文说明" },
      },
    });
    vi.mocked(check).mockResolvedValue(update as never);

    await useUpdates.getState().checkNow();
    expect(useUpdates.getState().info?.bodyI18n).toEqual({
      en: "English fallback",
      "zh-CN": "中文说明",
    });
  });

  it("ignores malformed notes_i18n", async () => {
    const update = makeUpdate({
      rawJson: { notes_i18n: ["not", "a", "map"] },
    });
    vi.mocked(check).mockResolvedValue(update as never);

    await useUpdates.getState().checkNow();
    expect(useUpdates.getState().info?.bodyI18n).toBeNull();
  });

  it("auto-downloads when enabled and stops at downloaded (never installs)", async () => {
    storeState.settings = {
      ...baseSettings(),
      auto_download_updates: true,
    };
    const update = makeUpdate();
    vi.mocked(check).mockResolvedValue(update as never);

    await useUpdates.getState().checkNow();
    await vi.waitFor(() => expect(useUpdates.getState().phase).toBe("downloaded"));

    expect(update.download).toHaveBeenCalledTimes(1);
    expect(update.install).not.toHaveBeenCalled();
    expect(useUpdates.getState().progress).toEqual({
      downloaded: 100,
      total: 100,
    });
  });

  it("keeps the resource and returns to available when a download fails", async () => {
    const update = makeUpdate({
      download: vi.fn(async () => {
        throw new Error("network down");
      }),
    });
    vi.mocked(check).mockResolvedValue(update as never);

    await useUpdates.getState().checkNow();
    await useUpdates.getState().startDownload();

    expect(useUpdates.getState().phase).toBe("available");
    expect(useUpdates.getState().error).toContain("network down");
    expect(update.close).not.toHaveBeenCalled();
  });

  it("records check failures without touching the notification system", async () => {
    vi.mocked(check).mockRejectedValue(new Error("manifest 404"));
    await useUpdates.getState().autoCheck("startup");
    expect(useUpdates.getState().phase).toBe("error");
    expect(useUpdates.getState().error).toContain("manifest 404");
  });

  it("skip persists, closes the resource and stays quiet on auto-checks", async () => {
    const first = makeUpdate();
    vi.mocked(check).mockResolvedValue(first as never);
    await useUpdates.getState().checkNow();
    expect(useUpdates.getState().phase).toBe("available");

    await useUpdates.getState().skipVersion();
    expect(storage.get("httpc.skippedUpdateVersion")).toBe("0.2.0");
    expect(first.close).toHaveBeenCalledTimes(1);
    expect(useUpdates.getState().phase).toBe("idle");

    const second = makeUpdate();
    vi.mocked(check).mockResolvedValue(second as never);
    await useUpdates.getState().autoCheck("startup");
    expect(second.close).toHaveBeenCalledTimes(1);
    expect(useUpdates.getState().phase).toBe("idle");

    const third = makeUpdate();
    vi.mocked(check).mockResolvedValue(third as never);
    await useUpdates.getState().checkNow();
    expect(useUpdates.getState().phase).toBe("available");
    expect(third.close).not.toHaveBeenCalled();
  });

  it("dedupes concurrent checks (StrictMode / startup + settings)", async () => {
    let resolveCheck!: (value: unknown) => void;
    vi.mocked(check).mockReturnValue(
      new Promise((resolve) => {
        resolveCheck = resolve;
      }) as never,
    );

    const first = useUpdates.getState().checkNow();
    const second = useUpdates.getState().checkNow();
    expect(check).toHaveBeenCalledTimes(1);
    resolveCheck(null);
    await Promise.all([first, second]);
  });

  it("closes the previous resource only after a successful replacement check", async () => {
    const first = makeUpdate({ version: "0.2.0" });
    vi.mocked(check).mockResolvedValueOnce(first as never);
    await useUpdates.getState().checkNow();
    expect(first.close).not.toHaveBeenCalled();

    const failing = makeUpdate();
    vi.mocked(check).mockRejectedValueOnce(new Error("offline"));
    await useUpdates.getState().checkNow();
    expect(first.close).not.toHaveBeenCalled();
    expect(useUpdates.getState().phase).toBe("available");
    expect(failing.close).not.toHaveBeenCalled();

    const second = makeUpdate({ version: "0.3.0" });
    vi.mocked(check).mockResolvedValueOnce(second as never);
    await useUpdates.getState().checkNow();
    expect(first.close).toHaveBeenCalledTimes(1);
    expect(second.close).not.toHaveBeenCalled();
    expect(useUpdates.getState().info?.version).toBe("0.3.0");
  });

  it("skips automatic checks while offline", async () => {
    storeState.offline = true;
    await useUpdates.getState().autoCheck("startup");
    expect(check).not.toHaveBeenCalled();
  });

  it("throttles the Settings-triggered check after an automatic check", async () => {
    vi.mocked(check).mockResolvedValue(null);
    await useUpdates.getState().autoCheck("startup");
    await useUpdates.getState().autoCheck("settings");
    expect(check).toHaveBeenCalledTimes(1);
  });

  it("later keeps the resource; skip releases it", async () => {
    const update = makeUpdate();
    vi.mocked(check).mockResolvedValue(update as never);
    await useUpdates.getState().checkNow();

    useUpdates.getState().later();
    expect(update.close).not.toHaveBeenCalled();
    expect(useUpdates.getState().dismissedVersion).toBe("0.2.0");
    expect(useUpdates.getState().dialogOpen).toBe(false);

    await useUpdates.getState().skipVersion();
    expect(update.close).toHaveBeenCalledTimes(1);
  });

  it("passes the manual proxy to check()", async () => {
    storeState.settings = {
      ...baseSettings(),
      proxy: { mode: "manual" },
    };
    effectiveProxy.mockResolvedValue("http://127.0.0.1:7897");
    vi.mocked(check).mockResolvedValue(null);

    await useUpdates.getState().checkNow();
    expect(check).toHaveBeenCalledWith({
      timeout: 15000,
      proxy: "http://127.0.0.1:7897",
    });
  });

  it("blocks installation in development", async () => {
    vi.stubEnv("DEV", true);
    const update = makeUpdate();
    vi.mocked(check).mockResolvedValue(update as never);
    await useUpdates.getState().checkNow();
    await useUpdates.getState().startDownload();
    expect(useUpdates.getState().phase).toBe("downloaded");

    await useUpdates.getState().install();
    expect(update.install).not.toHaveBeenCalled();
    expect(useUpdates.getState().error).toBe("updates.devInstallBlocked");
  });

  it("aborts installation when dirty buffers cannot be saved", async () => {
    const update = makeUpdate();
    vi.mocked(check).mockResolvedValue(update as never);
    await useUpdates.getState().checkNow();
    await useUpdates.getState().startDownload();
    storeState.saveAllDirty = async () => false;

    await useUpdates.getState().install();
    expect(update.install).not.toHaveBeenCalled();
    expect(useUpdates.getState().phase).toBe("downloaded");
    expect(useUpdates.getState().error).toBe("updates.saveFailed");
  });

  it("installs, then relaunches on non-Windows flows", async () => {
    const update = makeUpdate();
    vi.mocked(check).mockResolvedValue(update as never);
    await useUpdates.getState().checkNow();
    await useUpdates.getState().startDownload();

    await useUpdates.getState().install();
    expect(update.install).toHaveBeenCalledTimes(1);
    expect(relaunch).toHaveBeenCalledTimes(1);
  });

  it("returns to downloaded when the installer fails", async () => {
    const update = makeUpdate({
      install: vi.fn(async () => {
        throw new Error("installer crashed");
      }),
    });
    vi.mocked(check).mockResolvedValue(update as never);
    await useUpdates.getState().checkNow();
    await useUpdates.getState().startDownload();

    await useUpdates.getState().install();

    expect(useUpdates.getState().phase).toBe("downloaded");
    expect(useUpdates.getState().error).toContain("installer crashed");
    expect(relaunch).not.toHaveBeenCalled();
  });

  it("treats a browser-offline navigator as offline", async () => {
    vi.stubGlobal("navigator", { onLine: false });
    await useUpdates.getState().autoCheck("startup");
    expect(check).not.toHaveBeenCalled();
  });

  it("is inert outside Tauri and while a busy phase runs", async () => {
    vi.mocked(isTauri).mockReturnValue(false);
    await useUpdates.getState().checkNow();
    expect(useUpdates.getState().phase).toBe("error");
    expect(useUpdates.getState().error).toBe("updates.desktopOnly");

    await useUpdates.getState().init();
    expect(getVersion).not.toHaveBeenCalled();

    await useUpdates.getState().startDownload();
    await useUpdates.getState().install();
    expect(relaunch).not.toHaveBeenCalled();

    vi.mocked(isTauri).mockReturnValue(true);
    useUpdates.setState({ phase: "downloading" });
    await useUpdates.getState().autoCheck("startup");
    await useUpdates.getState().checkNow();
    expect(check).not.toHaveBeenCalled();
    useUpdates.setState({ phase: "idle" });
  });

  it("initializes only once", async () => {
    await useUpdates.getState().init();
    await useUpdates.getState().init();
    expect(getVersion).toHaveBeenCalledTimes(1);
  });

  it("ignores a failed proxy lookup and still checks", async () => {
    storeState.settings = { ...baseSettings(), proxy: { mode: "manual" } };
    effectiveProxy.mockRejectedValue(new Error("no proxy"));

    await useUpdates.getState().checkNow();

    expect(effectiveProxy).toHaveBeenCalled();
    expect(check).toHaveBeenCalledWith({ timeout: 15_000 });
  });

  it("drops a check that lost the session race, without touching state", async () => {
    const update = makeUpdate();
    let resolveCheck: ((value: unknown) => void) | null = null;
    vi.mocked(check).mockImplementation(
      () =>
        new Promise((resolve) => {
          resolveCheck = resolve;
        }) as never,
    );
    const pending = useUpdates.getState().checkNow();
    await vi.waitFor(() => expect(check).toHaveBeenCalled());
    await useUpdates.getState().reset();
    resolveCheck!(update);
    await pending;

    expect(useUpdates.getState().phase).toBe("idle");
    expect(update.close).toHaveBeenCalled();

    let rejectCheck: ((error: Error) => void) | null = null;
    vi.mocked(check).mockImplementation(
      () =>
        new Promise((_, reject) => {
          rejectCheck = reject;
        }) as never,
    );
    const failing = useUpdates.getState().checkNow();
    await vi.waitFor(() => expect(vi.mocked(check).mock.calls.length).toBeGreaterThan(1));
    await useUpdates.getState().reset();
    rejectCheck!(new Error("late failure"));
    await failing;
    expect(useUpdates.getState().phase).toBe("idle");
    expect(useUpdates.getState().error).toBeNull();
  });

  it("ignores skip requests without a version or a downloadable phase", async () => {
    await useUpdates.getState().skipVersion();
    expect(storage.has("httpc.skippedUpdateVersion")).toBe(false);

    useUpdates.setState({
      info: {
        version: "0.2.0",
        currentVersion: "0.1.0",
        date: null,
        body: null,
        bodyI18n: null,
      },
      phase: "idle",
    });
    await useUpdates.getState().skipVersion();
    expect(storage.has("httpc.skippedUpdateVersion")).toBe(false);
    useUpdates.setState({ info: null });
  });

  it("opens and closes the release dialog, remembering a dismissal", async () => {
    const update = makeUpdate();
    vi.mocked(check).mockResolvedValue(update as never);
    await useUpdates.getState().checkNow();

    useUpdates.getState().openDialog();
    expect(useUpdates.getState().dialogOpen).toBe(true);
    useUpdates.getState().closeDialog();
    expect(useUpdates.getState().dialogOpen).toBe(false);
    expect(useUpdates.getState().dismissedVersion).toBe("0.2.0");
  });
});

describe("resolveUpdateNotes", () => {
  const info = (overrides: Partial<UpdateInfo> = {}): UpdateInfo => ({
    version: "0.2.0",
    currentVersion: "0.1.0",
    date: null,
    body: "fallback",
    bodyI18n: null,
    ...overrides,
  });

  it("prefers the active language", () => {
    expect(
      resolveUpdateNotes(info({ bodyI18n: { en: "English", "zh-CN": "中文" } }), "zh-CN"),
    ).toBe("中文");
  });

  it("falls back to English, then to the plain notes field", () => {
    expect(resolveUpdateNotes(info({ bodyI18n: { en: "English" } }), "zh-CN")).toBe("English");
    expect(resolveUpdateNotes(info({ bodyI18n: { "zh-CN": "中文" } }), "en")).toBe("fallback");
    expect(resolveUpdateNotes(info(), "zh-CN")).toBe("fallback");
  });
});
