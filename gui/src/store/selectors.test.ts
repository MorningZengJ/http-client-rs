import { describe, expect, it } from "vitest";
import { shallow } from "zustand/shallow";

import type { AppState, OpenTab } from "./types";
import { activeContent, activeTab, activeTabMeta, tabMeta, tabMetaAt } from "./selectors";

function makeTab(overrides: Partial<OpenTab> = {}): OpenTab {
  return {
    path: "C:/ws/api.http",
    fileName: "api.http",
    kind: "http",
    content: "GET https://example.com",
    dirty: false,
    mergeBase: "GET https://example.com",
    lastDiskContent: "GET https://example.com",
    requests: [{ index: 0, name: null, method: "GET", url: "https://example.com", line: 1 }],
    selectedIndex: 0,
    environments: ["dev"],
    activeEnv: "dev",
    diagnostics: [],
    inheritedHeaders: [],
    results: [],
    ...overrides,
  };
}

function makeState(tabs: OpenTab[], activePath: string | null): AppState {
  return { tabs, activePath } as AppState;
}

describe("store selectors", () => {
  it("resolves the active tab by path", () => {
    const first = makeTab();
    const second = makeTab({ path: "C:/ws/other.http", fileName: "other.http" });
    const state = makeState([first, second], second.path);

    expect(activeTab(state)).toBe(second);
    expect(activeTab(makeState([first], null))).toBeNull();
  });

  it("projects metadata without copying the buffer", () => {
    const tab = makeTab();
    const meta = tabMeta(tab);

    expect(meta).not.toBeNull();
    expect(meta?.fileName).toBe("api.http");
    expect(meta).not.toHaveProperty("content");
    expect(tabMeta(null)).toBeNull();
  });

  it("keeps metadata shallow-equal while only the buffer changes", () => {
    // A keystroke replaces the tab object but keeps the parsed requests
    // and environment arrays by identity (see `patchTab`).
    const base = makeTab();
    const before = tabMeta(base);
    const after = tabMeta({ ...base, content: "GET https://example.com\n\n" });

    expect(shallow(before, after)).toBe(true);
  });

  it("exposes the active buffer separately", () => {
    const tab = makeTab({ content: "GET https://example.com/x" });
    const state = makeState([tab], tab.path);

    expect(activeContent(state)).toBe("GET https://example.com/x");
    expect(activeContent(makeState([tab], null))).toBeNull();
    expect(activeContent(makeState([], null))).toBeNull();
  });

  it("finds tab metadata by path", () => {
    const tab = makeTab();
    expect(tabMetaAt([tab], tab.path)?.dirty).toBe(false);
    expect(tabMetaAt([tab], "C:/ws/missing.http")).toBeNull();
  });

  it("narrows the active tab to metadata", () => {
    const tab = makeTab({ dirty: true });
    const meta = activeTabMeta(makeState([tab], tab.path));

    expect(meta?.dirty).toBe(true);
    expect(shallow(meta, tabMeta(tab))).toBe(true);
    expect(activeTabMeta(makeState([tab], null))).toBeNull();
  });
});
