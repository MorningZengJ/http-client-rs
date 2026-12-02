// @vitest-environment jsdom
import en from "../i18n/en";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MantineProvider } from "@mantine/core";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { OpenTab } from "../store";
import { RequestIntentionMenu, type IntentionAnchor } from "./RequestIntentionMenu";

// The store is mocked so `useStore(selector)` reads a mutable state object
// and `useStore.getState()` returns the same object — the component copies
// cURL against the latest store state, which one test specifically checks.
const store = vi.hoisted(() => {
  interface State {
    running: boolean;
    tabs: unknown[];
    workspaceRoots: string[];
    selectRequest: ReturnType<typeof vi.fn>;
    runSelected: ReturnType<typeof vi.fn>;
    setActiveEnv: ReturnType<typeof vi.fn>;
  }
  const state: State = {
    running: false,
    tabs: [],
    workspaceRoots: [],
    selectRequest: vi.fn(),
    runSelected: vi.fn(),
    setActiveEnv: vi.fn(),
  };
  const useStore = ((selector: (value: State) => unknown) =>
    selector(state)) as unknown as {
    (selector: (value: State) => unknown): unknown;
    getState: () => State;
  };
  useStore.getState = () => state;
  return { state, useStore };
});

const apiMocks = vi.hoisted(() => ({ resolveRequest: vi.fn() }));
const copyMocks = vi.hoisted(() => ({ copyText: vi.fn() }));
const notifyMocks = vi.hoisted(() => ({ notify: vi.fn() }));
const curlMocks = vi.hoisted(() => ({
  toCurl: vi.fn((request: { url: string }) => `curl '${request.url}'`),
}));

vi.mock("../store", () => ({ useStore: store.useStore }));
vi.mock("../api", () => ({ api: { resolveRequest: apiMocks.resolveRequest } }));
vi.mock("../clipboard", () => ({ copyText: copyMocks.copyText }));
vi.mock("../notifications", () => ({ notify: notifyMocks.notify }));
vi.mock("../curl", () => ({ toCurl: curlMocks.toCurl }));

// Real English strings, without booting i18next: lookup the nested key and
// interpolate `options` the way the component's labels expect.
vi.mock("react-i18next", async () => {
  const english = (await import("../i18n/en")).default;
  const lookup = (path: string): unknown =>
    path
      .split(".")
      .reduce<unknown>(
        (value, key) =>
          value && typeof value === "object"
            ? (value as Record<string, unknown>)[key]
            : undefined,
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

function makeTab(overrides: Partial<OpenTab> = {}): OpenTab {
  return {
    path: "C:/ws/menu.http",
    fileName: "menu.http",
    kind: "http",
    content: "### a\nGET http://one/\n",
    dirty: false,
    mergeBase: "",
    lastDiskContent: null,
    requests: [
      { index: 0, name: "a", method: "GET", url: "http://one/", line: 2 },
    ],
    selectedIndex: null,
    environments: ["dev", "prod"],
    activeEnv: "dev",
    diagnostics: [],
    results: [],
    ...overrides,
  };
}

const anchor: IntentionAnchor = {
  requestIndex: 0,
  line: 2,
  top: 10,
  left: 20,
};

function renderMenu(
  tab: OpenTab,
  value: IntentionAnchor | null = anchor,
  onClose = vi.fn(),
) {
  return render(
    <MantineProvider>
      <RequestIntentionMenu anchor={value} tab={tab} onClose={onClose} />
    </MantineProvider>,
  );
}

/** Mantine's menuitem role naming is unreliable under jsdom (the same DOM
 *  is reachable by text), so locate the row by its visible label. */
function menuItem(label: string): HTMLButtonElement {
  const button = screen.getByText(label).closest("button");
  if (!button) throw new Error(`menu item ${label!} is not inside a button`);
  return button;
}

beforeEach(() => {
  store.state.running = false;
  store.state.selectRequest.mockClear();
  store.state.runSelected.mockClear();
  store.state.setActiveEnv.mockClear();
  apiMocks.resolveRequest.mockReset();
  copyMocks.copyText.mockReset();
  notifyMocks.notify.mockClear();
  curlMocks.toCurl.mockClear();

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

describe("RequestIntentionMenu", () => {
  it("renders the run row, environments, and cURL action", async () => {
    const tab = makeTab();
    store.state.tabs = [tab];
    renderMenu(tab);

    expect(
      await screen.findByText("Run with 'dev' environment"),
    ).toBeTruthy();
    expect(screen.getByText("Switch environment")).toBeTruthy();
    expect(menuItem("<no environment>")).toBeTruthy();
    expect(menuItem("dev")).toBeTruthy();
    expect(menuItem("prod")).toBeTruthy();
    expect(menuItem("Convert to cURL and copy to clipboard")).toBeTruthy();
  });

  it("renders no menu while the anchor is closed", () => {
    const tab = makeTab();
    store.state.tabs = [tab];
    renderMenu(tab, null);
    expect(screen.queryByRole("menuitem")).toBeNull();
  });

  it("marks the active environment with a check icon", async () => {
    const tab = makeTab();
    store.state.tabs = [tab];
    renderMenu(tab);

    const dev = await screen.findByText("dev");
    const prod = screen.getByText("prod");
    const devButton = dev.closest("button");
    const prodButton = prod.closest("button");
    expect(devButton?.querySelector("svg")).not.toBeNull();
    expect(prodButton?.querySelector("svg")).toBeNull();
  });

  it("switches environments through the store", async () => {
    const tab = makeTab();
    store.state.tabs = [tab];
    renderMenu(tab);

    fireEvent.click(await screen.findByText("prod"));
    expect(store.state.setActiveEnv).toHaveBeenCalledWith("prod", tab.path);

    fireEvent.click(screen.getByText("<no environment>"));
    expect(store.state.setActiveEnv).toHaveBeenCalledWith(null, tab.path);
  });

  it("runs the request under the caret", async () => {
    const tab = makeTab();
    store.state.tabs = [tab];
    renderMenu(tab);

    fireEvent.click(await screen.findByText("Run with 'dev' environment"));
    expect(store.state.selectRequest).toHaveBeenCalledWith(0);
    expect(store.state.runSelected).toHaveBeenCalledTimes(1);
  });

  it("disables Run while a request is in flight", async () => {
    const tab = makeTab();
    store.state.tabs = [tab];
    store.state.running = true;
    renderMenu(tab);

    await screen.findByText("Run with 'dev' environment");
    const run = menuItem("Run with 'dev' environment");
    expect(run.getAttribute("data-disabled")).not.toBeNull();
    fireEvent.click(run);
    expect(store.state.selectRequest).not.toHaveBeenCalled();
  });

  it("copies cURL with the latest store environment, not the render snapshot", async () => {
    const tab = makeTab({ activeEnv: "dev" });
    // The menu switched to prod after this render; the copy must use prod.
    store.state.tabs = [makeTab({ activeEnv: "prod" })];
    apiMocks.resolveRequest.mockResolvedValue({
      request: { url: "http://one/" },
      resolved: true,
      warning: null,
    });
    renderMenu(tab);

    await screen.findByText("Convert to cURL and copy to clipboard");
    fireEvent.click(menuItem("Convert to cURL and copy to clipboard"));

    await waitFor(() =>
      expect(apiMocks.resolveRequest).toHaveBeenCalledWith(
        tab.path,
        tab.content,
        anchor.line,
        "prod",
        store.state.workspaceRoots,
      ),
    );
    expect(curlMocks.toCurl).toHaveBeenCalledWith({ url: "http://one/" });
    expect(copyMocks.copyText).toHaveBeenCalledWith("curl 'http://one/'");
    expect(notifyMocks.notify).not.toHaveBeenCalled();
  });

  it("still copies and reports a degraded resolution as a warning", async () => {
    const tab = makeTab();
    store.state.tabs = [tab];
    apiMocks.resolveRequest.mockResolvedValue({
      request: { url: "http://one/" },
      resolved: true,
      warning: "invalid environment file",
    });
    renderMenu(tab);

    await screen.findByText("Convert to cURL and copy to clipboard");
    fireEvent.click(menuItem("Convert to cURL and copy to clipboard"));

    await waitFor(() =>
      expect(copyMocks.copyText).toHaveBeenCalledWith("curl 'http://one/'"),
    );
    expect(notifyMocks.notify).toHaveBeenCalledWith(
      expect.objectContaining({
        level: "warning",
        title: en.requestActions.copyCurlWarning,
        detail: "invalid environment file",
      }),
    );
  });

  it("reports an error when the line has no request", async () => {
    const tab = makeTab();
    store.state.tabs = [tab];
    apiMocks.resolveRequest.mockResolvedValue({
      request: null,
      resolved: false,
      warning: null,
    });
    renderMenu(tab);

    await screen.findByText("Convert to cURL and copy to clipboard");
    fireEvent.click(menuItem("Convert to cURL and copy to clipboard"));

    await waitFor(() =>
      expect(notifyMocks.notify).toHaveBeenCalledWith(
        expect.objectContaining({
          level: "error",
          title: en.requestActions.copyCurlFailed,
          detail: en.requestActions.copyCurlNoRequest,
        }),
      ),
    );
    expect(copyMocks.copyText).not.toHaveBeenCalled();
  });

  it("reports an error when resolving throws", async () => {
    const tab = makeTab();
    store.state.tabs = [tab];
    apiMocks.resolveRequest.mockRejectedValue(new Error("boom"));
    renderMenu(tab);

    await screen.findByText("Convert to cURL and copy to clipboard");
    fireEvent.click(menuItem("Convert to cURL and copy to clipboard"));

    await waitFor(() =>
      expect(notifyMocks.notify).toHaveBeenCalledWith(
        expect.objectContaining({
          level: "error",
          title: en.requestActions.copyCurlFailed,
          detail: expect.stringContaining("boom"),
        }),
      ),
    );
    expect(copyMocks.copyText).not.toHaveBeenCalled();
  });
});
