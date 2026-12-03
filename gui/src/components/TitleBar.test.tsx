// @vitest-environment jsdom
import { MantineProvider } from "@mantine/core";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { TitleBar, workspaceLabel } from "./TitleBar";

const store = vi.hoisted(() => {
  interface State {
    workspaceRoots: string[];
    addFolder: ReturnType<typeof vi.fn>;
    openFilePicker: ReturnType<typeof vi.fn>;
    rescanWorkspace: ReturnType<typeof vi.fn>;
    openSettings: ReturnType<typeof vi.fn>;
  }
  const state: State = {
    workspaceRoots: [],
    addFolder: vi.fn().mockResolvedValue(undefined),
    openFilePicker: vi.fn().mockResolvedValue(undefined),
    rescanWorkspace: vi.fn().mockResolvedValue(undefined),
    openSettings: vi.fn(),
  };
  const useStore = ((selector: (value: State) => unknown) => selector(state)) as unknown as {
    (selector: (value: State) => unknown): unknown;
    getState: () => State;
  };
  useStore.getState = () => state;
  return { state, useStore };
});

const updates = vi.hoisted(() => ({
  checkNow: vi.fn().mockResolvedValue(undefined),
}));

const tauri = vi.hoisted(() => ({ desktop: true }));

const win = vi.hoisted(() => {
  const unlisten = vi.fn();
  const mocks = {
    maximize: { value: false },
    resizeHandler: null as (() => void) | null,
    unlisten,
    minimize: vi.fn().mockResolvedValue(undefined),
    toggleMaximize: vi.fn().mockResolvedValue(undefined),
    close: vi.fn().mockResolvedValue(undefined),
    destroy: vi.fn().mockResolvedValue(undefined),
    isMaximized: vi.fn(),
    onResized: vi.fn(),
  };
  mocks.isMaximized.mockImplementation(async () => mocks.maximize.value);
  mocks.onResized.mockImplementation(async (handler: () => void) => {
    mocks.resizeHandler = handler;
    return unlisten;
  });
  return mocks;
});

vi.mock("../store", () => ({ useStore: store.useStore }));
vi.mock("../updates", () => ({
  useUpdates: { getState: () => ({ checkNow: updates.checkNow }) },
}));
vi.mock("@tauri-apps/api/core", () => ({ isTauri: () => tauri.desktop }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => win }));

// Real English strings, without booting i18next (same pattern as
// RequestIntentionMenu.test.tsx).
vi.mock("react-i18next", async () => {
  const english = (await import("../i18n/en")).default;
  const lookup = (path: string): unknown =>
    path
      .split(".")
      .reduce<unknown>(
        (value, key) =>
          value && typeof value === "object" ? (value as Record<string, unknown>)[key] : undefined,
        english,
      );
  return {
    useTranslation: () => ({
      t: (key: string, options?: Record<string, unknown>) => {
        let text = String(lookup(key) ?? key);
        for (const [name, value] of Object.entries(options ?? {})) {
          text = text.split(`{{${name}}}`).join(String(value));
        }
        return text;
      },
    }),
  };
});

function renderBar() {
  return render(
    <MantineProvider>
      <TitleBar />
    </MantineProvider>,
  );
}

/** Mantine menu rows are rendered through a portal; find the visible label. */
function menuItem(label: string): HTMLButtonElement {
  const button = screen.getByText(label).closest("button");
  if (!button) throw new Error(`menu item ${label} is not inside a button`);
  return button;
}

async function openMenu() {
  fireEvent.click(screen.getByLabelText("Main menu"));
  await screen.findByText("Open File…");
}

beforeEach(() => {
  tauri.desktop = true;
  store.state.workspaceRoots = ["C:/work/http-client-rs"];
  store.state.addFolder.mockClear();
  store.state.openFilePicker.mockClear();
  store.state.rescanWorkspace.mockClear();
  store.state.openSettings.mockClear();
  updates.checkNow.mockClear();
  win.maximize.value = false;
  win.resizeHandler = null;
  win.minimize.mockClear();
  win.toggleMaximize.mockClear();
  win.close.mockClear();
  win.destroy.mockClear();
  win.isMaximized.mockClear();
  win.onResized.mockClear();
  win.unlisten.mockClear();

  // jsdom lacks these browser APIs; Mantine's popup positioning needs them.
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
  Object.defineProperty(window, "matchMedia", {
    writable: true,
    value: (query: string) => ({
      matches: false,
      media: query,
      onchange: null,
      addListener: vi.fn(),
      removeListener: vi.fn(),
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
      dispatchEvent: vi.fn(),
    }),
  });
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe("workspaceLabel", () => {
  it("uses the first root's folder name and tolerates separators", () => {
    expect(workspaceLabel(["C:/work/http-client-rs"])).toBe("http-client-rs");
    expect(workspaceLabel(["C:\\work\\http-client-rs\\"])).toBe("http-client-rs");
    expect(workspaceLabel([])).toBeNull();
  });
});

describe("TitleBar", () => {
  it("renders the project name, root count, and drag regions", () => {
    store.state.workspaceRoots = ["C:/work/http-client-rs", "C:/work/migu", "C:/work/eb"];
    const { container } = renderBar();

    expect(screen.getByText("http-client-rs")).toBeTruthy();
    expect(screen.getByText("+2")).toBeTruthy();

    const bar = container.querySelector(".titlebar");
    expect(bar?.getAttribute("data-tauri-drag-region")).toBe("deep");
    expect(
      container.querySelector(".titlebar-controls")?.getAttribute("data-tauri-drag-region"),
    ).toBe("false");
  });

  it("shows the empty state when no folder is open", () => {
    store.state.workspaceRoots = [];
    renderBar();
    expect(screen.getByText("No folder open")).toBeTruthy();
  });

  it("runs the main-menu actions", async () => {
    renderBar();

    await openMenu();
    fireEvent.click(menuItem("Open File…"));
    expect(store.state.openFilePicker).toHaveBeenCalledTimes(1);

    await openMenu();
    fireEvent.click(menuItem("Open Folder…"));
    expect(store.state.addFolder).toHaveBeenCalledTimes(1);

    await openMenu();
    fireEvent.click(menuItem("Rescan Workspace"));
    expect(store.state.rescanWorkspace).toHaveBeenCalledTimes(1);

    await openMenu();
    fireEvent.click(menuItem("Settings"));
    expect(store.state.openSettings).toHaveBeenCalledWith();

    await openMenu();
    fireEvent.click(menuItem("Check for Updates"));
    expect(updates.checkNow).toHaveBeenCalledTimes(1);

    await openMenu();
    fireEvent.click(menuItem("About httpc"));
    expect(store.state.openSettings).toHaveBeenCalledWith("about");
  });

  it("disables Rescan and Exit when they cannot run", async () => {
    store.state.workspaceRoots = [];
    renderBar();

    await openMenu();
    expect(menuItem("Rescan Workspace").hasAttribute("disabled")).toBe(true);

    tauri.desktop = false;
    cleanup();
    renderBar();
    await openMenu();
    expect(menuItem("Exit").hasAttribute("disabled")).toBe(true);
  });

  it("wires minimize, maximize/restore, and close", async () => {
    const view = renderBar();

    fireEvent.click(screen.getByLabelText("Minimize"));
    expect(win.minimize).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByLabelText("Maximize"));
    expect(win.toggleMaximize).toHaveBeenCalledTimes(1);

    win.maximize.value = true;
    win.resizeHandler?.();
    await waitFor(() => expect(screen.getByLabelText("Restore")).toBeTruthy());

    fireEvent.click(screen.getByLabelText("Close Window"));
    expect(win.close).toHaveBeenCalledTimes(1);
    expect(win.destroy).not.toHaveBeenCalled();

    view.unmount();
    expect(win.unlisten).toHaveBeenCalledTimes(1);
  });

  it("hides window controls outside Tauri", () => {
    tauri.desktop = false;
    renderBar();

    expect(screen.queryByLabelText("Minimize")).toBeNull();
    expect(screen.queryByLabelText("Maximize")).toBeNull();
    expect(screen.queryByLabelText("Close Window")).toBeNull();
    expect(win.minimize).not.toHaveBeenCalled();
    expect(win.onResized).not.toHaveBeenCalled();
  });
});
