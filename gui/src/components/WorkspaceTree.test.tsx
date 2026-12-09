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
vi.mock("./NewFileDialog", () => ({
  NewFileDialog: (props: { dir: string; onClose: () => void }) => (
    <div data-testid="new-file" data-dir={props.dir}>
      <button data-testid="new-file-close" onClick={props.onClose} />
    </div>
  ),
}));
vi.mock("./DeleteConfirmDialog", () => ({
  DeleteConfirmDialog: (props: {
    opened: boolean;
    items: { path: string }[];
    affectedTabs: { name: string; dirty: boolean }[];
    busy: boolean;
    error: string | null;
    onCancel: () => void;
    onConfirm: () => void;
  }) =>
    props.opened ? (
      <div
        data-testid="delete-dialog"
        data-affected={props.affectedTabs.map((t) => t.name).join(",")}
      >
        <span data-testid="delete-error">{props.error ?? ""}</span>
        <span data-testid="delete-busy">{String(props.busy)}</span>
        <span data-testid="delete-items">{props.items.map((item) => item.path).join(",")}</span>
        <button data-testid="delete-cancel" onClick={props.onCancel} />
        <button data-testid="delete-confirm" onClick={props.onConfirm} />
      </div>
    ) : null,
}));
vi.mock("@tanstack/react-virtual", () => ({
  useVirtualizer: (options: { count: number }) => ({
    getTotalSize: () => options.count * 24,
    getVirtualItems: () =>
      Array.from({ length: Math.min(options.count, 12) }, (_, index) => ({
        index,
        key: index,
        start: index * 24,
        size: 24,
      })),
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
  // Deferred: Mantine's Menu transition calls rAF from an effect and
  // breaks if the callback runs synchronously inside it.
  vi.stubGlobal("requestAnimationFrame", (callback: FrameRequestCallback) =>
    window.setTimeout(() => callback(0), 0),
  );
  vi.stubGlobal("cancelAnimationFrame", (id: number) => window.clearTimeout(id));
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
    expect(await screen.findByRole("button", { name: "Delete selected…" })).toBeTruthy();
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

  it("selects a shift-clicked range from the anchor", () => {
    const { container } = renderTree();
    const fileRow = container.querySelector<HTMLElement>(`[data-path="${FILE}"]`);
    const otherRow = container.querySelector<HTMLElement>(`[data-path="${OTHER}"]`);

    fireEvent.click(fileRow!);
    fireEvent.click(otherRow!, { shiftKey: true });

    expect(fileRow?.dataset.selected).toBe("true");
    expect(otherRow?.dataset.selected).toBe("true");
  });

  it("prunes a selection whose path disappears from the tree", () => {
    store.state.activePath = null;
    const { container, rerender } = renderTree();
    const otherRow = container.querySelector<HTMLElement>(`[data-path="${OTHER}"]`);
    fireEvent.click(otherRow!);
    expect(container.querySelector('[aria-label="Delete selected…"]')).not.toBeNull();

    // A rescan no longer returns OTHER.
    store.state.workspace = [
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
        ],
      },
    ];
    rerender(
      <MantineProvider>
        <WorkspaceTree />
      </MantineProvider>,
    );

    expect(container.querySelector('[aria-label="Delete selected…"]')).toBeNull();
  });
});

describe("WorkspaceTree toolbar, roots, and menus", () => {
  it("shows the empty state and runs the toolbar actions", () => {
    store.state.workspaceRoots = [];
    store.state.workspace = [];
    store.state.activePath = null;
    const { container } = renderTree();

    expect(container.querySelector(".rail-empty")).not.toBeNull();
    fireEvent.click(screen.getByText("Add folder…"));
    expect(store.state.addFolder).toHaveBeenCalled();

    const rescan = container.querySelector<HTMLButtonElement>('[aria-label="Rescan workspace"]')!;
    expect(rescan.disabled).toBe(true);
    fireEvent.click(container.querySelector('[aria-label="Open file…"]')!);
    expect(store.state.openFilePicker).toHaveBeenCalled();
    fireEvent.click(container.querySelector('[aria-label="Add folder"]')!);
    fireEvent.click(container.querySelector('[aria-label="Settings"]')!);
    expect(store.state.openSettings).toHaveBeenCalled();
  });

  it("shows the no-files hint for a scanned but empty root", () => {
    store.state.workspaceRoots = [ROOT];
    store.state.workspace = [{ path: ROOT, name: "ws", is_dir: true, children: [] }];
    store.state.activePath = null;
    renderTree();

    expect(screen.getByText(/No supported files found/)).toBeTruthy();
  });

  it("renders a missing mount and unmounts it from the row", () => {
    store.state.workspaceRoots = [ROOT, "C:/gone"];
    store.state.activePath = null;
    const { container } = renderTree();

    const missing = container.querySelector('[data-missing-path="C:/gone"]');
    expect(missing).not.toBeNull();
    fireEvent.click(missing!.querySelector(".missing-remove")!);
    expect(store.state.removeFolder).toHaveBeenCalledWith("C:/gone");
  });

  it("opens the new-file dialog from a folder and removes a root from its row", () => {
    const { container } = renderTree();

    fireEvent.click(container.querySelector(`[data-path="${SUB}"] .tree-new`)!);
    expect(screen.getByTestId("new-file").dataset.dir).toBe(SUB);

    fireEvent.click(container.querySelector(`[data-path="${ROOT}"] .tree-remove`)!);
    expect(store.state.removeFolder).toHaveBeenCalledWith(ROOT);
  });

  it("selects a right-clicked row but leaves nested affordances alone", () => {
    store.state.activePath = null;
    const { container } = renderTree();
    const otherRow = container.querySelector<HTMLElement>(`[data-path="${OTHER}"]`);
    const folderRow = container.querySelector<HTMLElement>(`[data-path="${SUB}"]`);

    fireEvent.contextMenu(otherRow!);
    expect(otherRow?.dataset.selected).toBe("true");

    // Right-clicking the chevron must not move the selection.
    fireEvent.contextMenu(folderRow!.querySelector(".tree-chevron")!);
    expect(folderRow?.dataset.selected).toBeUndefined();
    expect(otherRow?.dataset.selected).toBe("true");
  });

  it("handles Delete, repeated Delete, and Escape from the panel", async () => {
    store.state.deleteWorkspacePaths.mockResolvedValue({ deleted: [], failed: [] });
    const { container } = renderTree();
    const panel = container.querySelector(".workspace-panel")!;

    // The active file is selected on mount, so Delete opens the dialog.
    fireEvent.keyDown(panel, { key: "Delete" });
    expect(screen.getByTestId("delete-dialog")).toBeTruthy();
    expect(screen.getByTestId("delete-items").textContent).toBe(FILE);

    // A repeated key and a second Delete while the dialog is open are no-ops.
    fireEvent.keyDown(panel, { key: "Delete", repeat: true });
    fireEvent.keyDown(panel, { key: "Delete" });
    expect(screen.getAllByTestId("delete-dialog")).toHaveLength(1);

    fireEvent.click(screen.getByTestId("delete-cancel"));
    expect(screen.queryByTestId("delete-dialog")).toBeNull();

    // Escape clears the selection; Delete then has nothing to delete.
    fireEvent.keyDown(panel, { key: "Escape" });
    expect(container.querySelector('[aria-label="Delete selected…"]')).toBeNull();
    fireEvent.keyDown(panel, { key: "Delete" });
    expect(screen.queryByTestId("delete-dialog")).toBeNull();
  });

  it("confirms a delete, keeps affected tabs visible in the dialog", async () => {
    store.state.tabs = [{ path: FILE, fileName: "c.rest", dirty: true }];
    store.state.deleteWorkspacePaths.mockResolvedValue({
      deleted: [{ path: FILE, is_dir: false, undo_available: true }],
      failed: [],
    });
    const { container } = renderTree();
    fireEvent.click(container.querySelector(`[data-path="${FILE}"]`)!);
    fireEvent.keyDown(container.querySelector(".workspace-panel")!, { key: "Delete" });

    expect(screen.getByTestId("delete-dialog").dataset.affected).toBe("c.rest");
    fireEvent.click(screen.getByTestId("delete-confirm"));

    await waitFor(() => expect(store.state.deleteWorkspacePaths).toHaveBeenCalledWith([FILE]));
    await waitFor(() => expect(screen.queryByTestId("delete-dialog")).toBeNull());
  });

  it("keeps failed paths selected and shows the delete error", async () => {
    store.state.deleteWorkspacePaths.mockResolvedValue({
      deleted: [],
      failed: [{ path: FILE, error: "locked" }],
    });
    const { container } = renderTree();
    fireEvent.click(container.querySelector(`[data-path="${FILE}"]`)!);
    fireEvent.keyDown(container.querySelector(".workspace-panel")!, { key: "Delete" });
    fireEvent.click(screen.getByTestId("delete-confirm"));

    await waitFor(() => expect(screen.getByTestId("delete-error").textContent).toContain("locked"));
    expect(screen.getByTestId("delete-dialog")).toBeTruthy();
    expect(container.querySelector(`[data-path="${FILE}"]`)?.getAttribute("data-selected")).toBe(
      "true",
    );
  });

  it("reports a thrown delete failure inside the dialog", async () => {
    store.state.deleteWorkspacePaths.mockRejectedValue(new Error("boom"));
    const { container } = renderTree();
    fireEvent.click(container.querySelector(`[data-path="${FILE}"]`)!);
    fireEvent.keyDown(container.querySelector(".workspace-panel")!, { key: "Delete" });
    fireEvent.click(screen.getByTestId("delete-confirm"));

    await waitFor(() => expect(screen.getByTestId("delete-error").textContent).toContain("boom"));
    expect(screen.getByTestId("delete-dialog")).toBeTruthy();
  });

  it("toggles multi-select off and clears it from the blank tree area", () => {
    const { container } = renderTree();
    const otherRow = container.querySelector<HTMLElement>(`[data-path="${OTHER}"]`);

    fireEvent.click(otherRow!, { ctrlKey: true });
    expect(otherRow?.dataset.selected).toBe("true");
    fireEvent.click(otherRow!, { ctrlKey: true });
    expect(otherRow?.dataset.selected).toBeUndefined();

    fireEvent.click(otherRow!, { ctrlKey: true });
    fireEvent.click(container.querySelector(".tree-content")!);
    expect(otherRow?.dataset.selected).toBeUndefined();
    expect(container.querySelector('[aria-label="Delete selected…"]')).toBeNull();

    fireEvent.click(container.querySelector('[aria-label="Rescan workspace"]')!);
    expect(store.state.rescanWorkspace).toHaveBeenCalled();
  });

  it("leaves the delete dialog open on Escape and closes the new-file dialog", () => {
    const { container } = renderTree();
    const panel = container.querySelector(".workspace-panel")!;

    fireEvent.keyDown(panel, { key: "Delete" });
    fireEvent.keyDown(panel, { key: "Escape" });
    expect(screen.getByTestId("delete-dialog")).toBeTruthy();
    fireEvent.click(screen.getByTestId("delete-cancel"));

    fireEvent.click(container.querySelector(`[data-path="${SUB}"] .tree-new`)!);
    fireEvent.click(screen.getByTestId("new-file-close"));
    expect(screen.queryByTestId("new-file")).toBeNull();
  });

  it("flattens a large tree into the virtualized window", () => {
    const files = Array.from({ length: 401 }, (_, index) => ({
      path: `C:/ws/f${index}.http`,
      name: `f${index}.http`,
      is_dir: false,
    }));
    store.state.workspace = [{ path: ROOT, name: "ws", is_dir: true, children: files }];
    store.state.workspaceRoots = ["C:/gone", ROOT];
    store.state.activePath = null;
    const { container } = renderTree();

    expect(container.querySelector('[data-missing-path="C:/gone"]')).not.toBeNull();
    expect(container.querySelector('[data-path="C:/ws/f0.http"]')).not.toBeNull();
    expect(container.querySelector('[data-path="C:/ws/f5.http"]')).not.toBeNull();
    // Only the first window of rows is mounted.
    expect(container.querySelector('[data-path="C:/ws/f50.http"]')).toBeNull();
  });
});
