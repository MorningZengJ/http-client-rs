// @vitest-environment jsdom
import { MantineProvider } from "@mantine/core";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useLayout } from "../layout";
import type { WorkspaceNode } from "../types";
import { WorkspaceTree } from "./WorkspaceTree";

const ROOT = "C:/ws";
const SUB = "C:/ws/sub";
const FILE = "C:/ws/sub/c.rest";
const OTHER = "C:/ws/b.http";

function makeTree(): WorkspaceNode[] {
  return [
    {
      path: ROOT,
      name: "ws",
      is_dir: true,
      children: [
        {
          path: SUB,
          name: "sub",
          is_dir: true,
          children: [{ path: FILE, name: "c.rest", is_dir: false }],
        },
        { path: OTHER, name: "b.http", is_dir: false },
      ],
    },
  ];
}

const store = vi.hoisted(() => {
  interface State {
    workspaceRoots: string[];
    workspace: WorkspaceNode[];
    activePath: string | null;
    treeSelectRequest: { path: string; seq: number } | null;
    tabs: unknown[];
    addFolder: ReturnType<typeof vi.fn>;
    openFilePicker: ReturnType<typeof vi.fn>;
    rescanWorkspace: ReturnType<typeof vi.fn>;
    openPath: ReturnType<typeof vi.fn>;
    deleteWorkspacePaths: ReturnType<typeof vi.fn>;
    removeFolder: ReturnType<typeof vi.fn>;
    openSettings: ReturnType<typeof vi.fn>;
    createNewFile: ReturnType<typeof vi.fn>;
  }
  const state: State = {
    workspaceRoots: [],
    workspace: [],
    activePath: null,
    treeSelectRequest: null,
    tabs: [],
    addFolder: vi.fn().mockResolvedValue(undefined),
    openFilePicker: vi.fn().mockResolvedValue(undefined),
    rescanWorkspace: vi.fn().mockResolvedValue(undefined),
    openPath: vi.fn().mockResolvedValue(undefined),
    deleteWorkspacePaths: vi.fn().mockResolvedValue({ deleted: [], failed: [] }),
    removeFolder: vi.fn().mockResolvedValue(undefined),
    openSettings: vi.fn(),
    createNewFile: vi.fn().mockResolvedValue(undefined),
  };
  const useStore = ((selector: (value: State) => unknown) => selector(state)) as unknown as {
    (selector: (value: State) => unknown): unknown;
    getState: () => State;
  };
  useStore.getState = () => state;
  return { state, useStore };
});

vi.mock("../store", () => ({ useStore: store.useStore }));
vi.mock("./NewFileDialog", () => ({ NewFileDialog: () => null }));
vi.mock("./DeleteConfirmDialog", () => ({ DeleteConfirmDialog: () => null }));
vi.mock("@tanstack/react-virtual", () => ({
  useVirtualizer: () => ({
    getTotalSize: () => 0,
    getVirtualItems: () => [],
    scrollToIndex: vi.fn(),
    measureElement: vi.fn(),
  }),
}));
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
    initReactI18next: { type: "3rdParty", init: vi.fn() },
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

function renderTree() {
  return render(
    <MantineProvider>
      <WorkspaceTree />
    </MantineProvider>,
  );
}

beforeEach(() => {
  store.state.workspaceRoots = [ROOT];
  store.state.workspace = makeTree();
  store.state.activePath = FILE;
  store.state.treeSelectRequest = null;
  store.state.tabs = [];
  vi.clearAllMocks();
  useLayout.setState({ treeExpanded: new Set([ROOT, SUB]) });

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
  Element.prototype.scrollIntoView = vi.fn();
  vi.stubGlobal("requestAnimationFrame", (callback: FrameRequestCallback) => {
    callback(0);
    return 0;
  });
  vi.stubGlobal("cancelAnimationFrame", vi.fn());
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe("WorkspaceTree selection and expansion", () => {
  it("removes the selection count but keeps the delete action", async () => {
    const { container } = renderTree();

    expect(container.querySelector(".workspace-sel-count")).toBeNull();
    expect(screen.queryByText("1 selected")).toBeNull();
    expect(screen.queryByText("已选 1 项")).toBeNull();
    expect(await screen.findByTitle("Delete selected…")).toBeTruthy();
  });

  it("moves the highlight from the active file to a clicked folder", () => {
    const { container } = renderTree();
    const fileRow = container.querySelector<HTMLElement>(`[data-path="${FILE}"]`);
    const folderRow = container.querySelector<HTMLElement>(`[data-path="${SUB}"]`);
    expect(fileRow?.dataset.selected).toBe("true");

    fireEvent.click(folderRow!);

    expect(folderRow?.dataset.selected).toBe("true");
    expect(fileRow?.dataset.selected).toBeUndefined();
    expect(fileRow?.className).not.toContain("selected");
  });

  it("collapses the active file's folder and re-reveals it on a select request", async () => {
    const { container, rerender } = renderTree();
    const folderRow = () => container.querySelector<HTMLElement>(`[data-path="${SUB}"]`);
    const fileRow = () => container.querySelector<HTMLElement>(`[data-path="${FILE}"]`);
    expect(fileRow()).not.toBeNull();

    fireEvent.click(folderRow()!.querySelector(".tree-chevron")!);
    expect(fileRow()).toBeNull();
    expect(useLayout.getState().treeExpanded.has(SUB)).toBe(false);

    // A background rescan replaces the workspace array; the collapse must stick.
    store.state.workspace = makeTree();
    rerender(
      <MantineProvider>
        <WorkspaceTree />
      </MantineProvider>,
    );
    expect(fileRow()).toBeNull();

    // Clicking the editor pane emits `selectInTree`; reveal expands and selects.
    store.state.treeSelectRequest = { path: FILE, seq: 1 };
    rerender(
      <MantineProvider>
        <WorkspaceTree />
      </MantineProvider>,
    );

    await waitFor(() => expect(fileRow()).not.toBeNull());
    expect(fileRow()?.dataset.selected).toBe("true");
    expect(useLayout.getState().treeExpanded.has(SUB)).toBe(true);
  });

  it("selects the active file when the workspace scan arrives after mount", async () => {
    store.state.workspaceRoots = [];
    store.state.workspace = [];
    store.state.activePath = FILE;
    const { container, rerender } = renderTree();

    expect(container.querySelector(`[data-path="${FILE}"]`)).toBeNull();

    store.state.workspaceRoots = [ROOT];
    store.state.workspace = makeTree();
    rerender(
      <MantineProvider>
        <WorkspaceTree />
      </MantineProvider>,
    );

    await waitFor(() => expect(container.querySelector(`[data-path="${FILE}"]`)).not.toBeNull());
    expect(container.querySelector<HTMLElement>(`[data-path="${FILE}"]`)?.dataset.selected).toBe(
      "true",
    );
  });

  it("keeps Ctrl/Shift multi-select working", () => {
    const { container } = renderTree();
    const fileRow = container.querySelector<HTMLElement>(`[data-path="${FILE}"]`);
    const otherRow = container.querySelector<HTMLElement>(`[data-path="${OTHER}"]`);

    fireEvent.click(otherRow!, { ctrlKey: true });

    expect(fileRow?.dataset.selected).toBe("true");
    expect(otherRow?.dataset.selected).toBe("true");
    expect(container.querySelector(".workspace-sel-count")).toBeNull();
  });
});
