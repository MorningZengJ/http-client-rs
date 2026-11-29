import { beforeEach, describe, expect, it, vi } from "vitest";

// The store persists to localStorage; stub it before the dynamic import
// (same pattern as layout.test.ts).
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

const {
  useEditorLayout,
  MAIN_LEAF_ID,
  collectLeafIds,
  findLeaf,
  findLeafByPath,
  findSiblingNode,
  firstLeaf,
  zoneFromRatios,
  zoneToDirection,
} = await import("./editorLayout");

type EditorNode = import("./editorLayout").EditorNode;
type EditorLeaf = import("./editorLayout").EditorLeaf;
type EditorSplit = import("./editorLayout").EditorSplit;

const leaf = (
  id: string,
  tabs: string[] = [],
  activeTabId: string | null = null,
): EditorLeaf => ({
  type: "leaf",
  id,
  tabs,
  activeTabId: activeTabId ?? tabs[0] ?? null,
});

const split = (
  id: string,
  direction: "horizontal" | "vertical",
  children: [EditorNode, EditorNode],
  ratio = 0.5,
): EditorSplit => ({ type: "split", id, direction, ratio, children });

function reset(root: EditorNode) {
  useEditorLayout.setState({
    layout: root,
    activeLeafId: collectLeafIds(root)[0]!,
    drag: null,
    preview: null,
  });
}

const state = () => useEditorLayout.getState();

beforeEach(() => {
  storage.clear();
  reset(leaf(MAIN_LEAF_ID));
});

describe("editor split tree", () => {
  // MUST stay first: it depends on the store not having hydrated yet.
  it("does not persist before restore, so the previous layout survives startup", () => {
    const previous = JSON.stringify({
      v: 1,
      activeLeafId: MAIN_LEAF_ID,
      root: split("s1", "horizontal", [
        leaf(MAIN_LEAF_ID, ["a.http"], "a.http"),
        leaf("leaf-x", ["b.http"], "b.http"),
      ]),
    });
    storage.set("httpc.editorLayout", previous);
    reset(leaf(MAIN_LEAF_ID));
    // Session restore opens the files one by one; persisting here would
    // clobber the previous session's splits before restore() reads them.
    state().registerTab("a.http");
    state().registerTab("b.http");
    expect(storage.get("httpc.editorLayout")).toBe(previous);
    state().restore(new Set(["a.http", "b.http"]));
    const saved = JSON.parse(storage.get("httpc.editorLayout")!) as {
      root: EditorNode;
    };
    expect(saved.root.type).toBe("split");
    expect(findLeafByPath(saved.root, "b.http")?.id).toBe("leaf-x");
  });

  it("starts as a single main window", () => {
    expect(state().layout).toEqual(leaf(MAIN_LEAF_ID));
    expect(state().activeLeafId).toBe(MAIN_LEAF_ID);
  });

  it("splits right: source first, dragged tab in the new second window", () => {
    reset(leaf(MAIN_LEAF_ID, ["a.http", "b.http"], "a.http"));
    state().splitLeaf(MAIN_LEAF_ID, "right", "a.http");
    const { layout, activeLeafId } = state();
    expect(layout.type).toBe("split");
    if (layout.type !== "split") return;
    expect(layout.direction).toBe("horizontal");
    expect(layout.children[0]).toEqual(
      leaf(MAIN_LEAF_ID, ["b.http"], "b.http"),
    );
    const created = layout.children[1];
    expect(created.type).toBe("leaf");
    if (created.type !== "leaf") return;
    expect(created.tabs).toEqual(["a.http"]);
    expect(created.activeTabId).toBe("a.http");
    expect(activeLeafId).toBe(created.id);
  });

  it("splits top with the new window first", () => {
    reset(leaf(MAIN_LEAF_ID, ["a.http"], "a.http"));
    state().splitLeaf(MAIN_LEAF_ID, "top", null);
    const root = state().layout;
    expect(root.type).toBe("split");
    if (root.type !== "split") return;
    expect(root.direction).toBe("vertical");
    const top = root.children[0];
    expect(top.type).toBe("leaf");
    if (top.type !== "leaf") return;
    expect(top.tabs).toEqual([]);
    // The main window stays as the bottom child.
    expect(root.children[1]).toEqual(
      leaf(MAIN_LEAF_ID, ["a.http"], "a.http"),
    );
  });

  it("keeps the main window when its last tab moves into a new pane", () => {
    reset(leaf(MAIN_LEAF_ID, ["a.http"], "a.http"));
    state().splitLeaf(MAIN_LEAF_ID, "right", "a.http");
    const root = state().layout;
    expect(root.type).toBe("split");
    if (root.type !== "split") return;
    expect(root.children[0]).toEqual(leaf(MAIN_LEAF_ID, [], null));
    const created = root.children[1];
    expect(created.type === "leaf" && created.tabs).toEqual(["a.http"]);
  });

  it("collapses a non-main window emptied by a split", () => {
    reset(
      split("s1", "horizontal", [
        leaf(MAIN_LEAF_ID),
        leaf("leaf-x", ["a.http"], "a.http"),
      ]),
    );
    state().splitLeaf("leaf-x", "right", "a.http");
    const root = state().layout;
    expect(root.type).toBe("split");
    if (root.type !== "split") return;
    expect(root.children[0]).toEqual(leaf(MAIN_LEAF_ID));
    const created = root.children[1];
    expect(created.type === "leaf" && created.tabs).toEqual(["a.http"]);
  });

  it("splits a target window with a tab dragged in from another window", () => {
    reset(
      split("s1", "horizontal", [
        leaf(MAIN_LEAF_ID, ["a.http"], "a.http"),
        leaf("leaf-x", ["b.http"], "b.http"),
      ]),
    );
    // Drag a.http (owned by the main window) onto leaf-x's right edge.
    state().splitLeaf("leaf-x", "right", "a.http");
    const root = state().layout;
    if (root.type !== "split") throw new Error("expected split");
    // The main window lost its only tab but survives (Settings home).
    expect(root.children[0]).toEqual(leaf(MAIN_LEAF_ID, [], null));
    const inner = root.children[1];
    if (inner.type !== "split") throw new Error("expected nested split");
    expect(inner.children[0]).toEqual(
      leaf("leaf-x", ["b.http"], "b.http"),
    );
    const created = inner.children[1];
    expect(created.type === "leaf" && created.tabs).toEqual(["a.http"]);
    // The tab exists in exactly one window.
    expect(findLeafByPath(root, "a.http")?.id).toBe(created.id);
  });

  it("removes a non-main window emptied by a cross-window split", () => {
    reset(
      split("s1", "horizontal", [
        leaf(MAIN_LEAF_ID, ["a.http"], "a.http"),
        leaf("leaf-x", ["b.http"], "b.http"),
      ]),
    );
    // Drag b.http (owned by leaf-x) onto the main window's left edge.
    state().splitLeaf(MAIN_LEAF_ID, "left", "b.http");
    const root = state().layout;
    expect(root.type).toBe("split");
    if (root.type !== "split") return;
    expect(root.children[0].type === "leaf" && root.children[0].tabs).toEqual([
      "b.http",
    ]);
    expect(root.children[1]).toEqual(
      leaf(MAIN_LEAF_ID, ["a.http"], "a.http"),
    );
  });

  it("moves a tab between windows and activates it there", () => {
    reset(
      split("s1", "horizontal", [
        leaf(MAIN_LEAF_ID, ["a.http", "b.http"], "a.http"),
        leaf("leaf-x", ["c.http"], "c.http"),
      ]),
    );
    state().moveTab(MAIN_LEAF_ID, "b.http", "leaf-x");
    const root = state().layout;
    if (root.type !== "split") throw new Error("expected split");
    expect(root.children[0]).toEqual(
      leaf(MAIN_LEAF_ID, ["a.http"], "a.http"),
    );
    expect(root.children[1]).toEqual(
      leaf("leaf-x", ["c.http", "b.http"], "b.http"),
    );
    expect(state().activeLeafId).toBe("leaf-x");
  });

  it("removes a non-main window emptied by a move", () => {
    reset(
      split("s1", "horizontal", [
        leaf(MAIN_LEAF_ID, ["a.http"], "a.http"),
        leaf("leaf-x", ["b.http"], "b.http"),
      ]),
    );
    state().moveTab("leaf-x", "b.http", MAIN_LEAF_ID);
    expect(state().layout).toEqual(
      leaf(MAIN_LEAF_ID, ["a.http", "b.http"], "b.http"),
    );
    expect(state().activeLeafId).toBe(MAIN_LEAF_ID);
  });

  it("reorders tabs within a strip around the drop target", () => {
    reset(leaf(MAIN_LEAF_ID, ["a", "b", "c"], "a"));
    state().reorderTab(MAIN_LEAF_ID, "a", "c", false);
    expect(state().layout).toEqual(leaf(MAIN_LEAF_ID, ["b", "c", "a"], "a"));
    state().reorderTab(MAIN_LEAF_ID, "a", "b", true);
    expect(state().layout).toEqual(leaf(MAIN_LEAF_ID, ["a", "b", "c"], "a"));
  });

  it("closes a split window, migrating its tabs to the sibling", () => {
    reset(
      split("s1", "horizontal", [
        leaf(MAIN_LEAF_ID, ["a.http"], "a.http"),
        leaf("leaf-x", ["b.http", "c.http"], "c.http"),
      ]),
    );
    state().removeLeaf("leaf-x");
    expect(state().layout).toEqual(
      leaf(MAIN_LEAF_ID, ["a.http", "b.http", "c.http"], "a.http"),
    );
    expect(state().activeLeafId).toBe(MAIN_LEAF_ID);
  });

  it("refuses to close the main window or the last window", () => {
    reset(
      split("s1", "horizontal", [
        leaf(MAIN_LEAF_ID, ["a.http"], "a.http"),
        leaf("leaf-x", ["b.http"], "b.http"),
      ]),
    );
    state().removeLeaf(MAIN_LEAF_ID);
    expect(collectLeafIds(state().layout)).toEqual([MAIN_LEAF_ID, "leaf-x"]);
    reset(leaf(MAIN_LEAF_ID, ["a.http"], "a.http"));
    state().removeLeaf(MAIN_LEAF_ID);
    expect(state().layout).toEqual(leaf(MAIN_LEAF_ID, ["a.http"], "a.http"));
  });

  it("unregisters closed files and keeps the main window alive", () => {
    reset(
      split("s1", "horizontal", [
        leaf(MAIN_LEAF_ID, ["a.http"], "a.http"),
        leaf("leaf-x", ["b.http"], "b.http"),
      ]),
    );
    state().unregisterTab("b.http");
    expect(state().layout).toEqual(leaf(MAIN_LEAF_ID, ["a.http"], "a.http"));
    state().unregisterTab("a.http");
    expect(state().layout).toEqual(leaf(MAIN_LEAF_ID, [], null));
  });

  it("registers new files in the focused window and activates them", () => {
    reset(
      split("s1", "horizontal", [
        leaf(MAIN_LEAF_ID, ["a.http"], "a.http"),
        leaf("leaf-x", ["b.http"], "b.http"),
      ]),
    );
    useEditorLayout.setState({ activeLeafId: "leaf-x" });
    state().registerTab("c.http");
    const root = state().layout;
    if (root.type !== "split") throw new Error("expected split");
    expect(root.children[1]).toEqual(
      leaf("leaf-x", ["b.http", "c.http"], "c.http"),
    );
  });

  it("clamps ratios and resets them on demand", () => {
    reset(
      split("s1", "horizontal", [
        leaf(MAIN_LEAF_ID),
        leaf("leaf-x"),
      ]),
    );
    state().setRatio("s1", 0.99);
    expect((state().layout as EditorSplit).ratio).toBe(0.95);
    state().setRatio("s1", 0.5);
    expect((state().layout as EditorSplit).ratio).toBe(0.5);
  });

  it("restores a persisted layout, dropping unknown paths and empties", () => {
    storage.set(
      "httpc.editorLayout",
      JSON.stringify({
        v: 1,
        activeLeafId: "leaf-x",
        root: split("s1", "vertical", [
          leaf(MAIN_LEAF_ID, ["a.http"], "a.http"),
          leaf("leaf-x", ["gone.http", "b.http"], "gone.http"),
        ]),
      }),
    );
    state().restore(new Set(["a.http", "b.http"]));
    const root = state().layout;
    if (root.type !== "split") throw new Error("expected split");
    expect(root.direction).toBe("vertical");
    expect(root.children[0]).toEqual(
      leaf(MAIN_LEAF_ID, ["a.http"], "a.http"),
    );
    expect(root.children[1]).toEqual(leaf("leaf-x", ["b.http"], "b.http"));
    expect(state().activeLeafId).toBe("leaf-x");
  });

  it("restore collapses a window whose files all vanished", () => {
    storage.set(
      "httpc.editorLayout",
      JSON.stringify({
        v: 1,
        activeLeafId: "leaf-x",
        root: split("s1", "horizontal", [
          leaf(MAIN_LEAF_ID, ["a.http"], "a.http"),
          leaf("leaf-x", ["gone.http"], "gone.http"),
        ]),
      }),
    );
    state().restore(new Set(["a.http"]));
    expect(state().layout).toEqual(
      leaf(MAIN_LEAF_ID, ["a.http"], "a.http"),
    );
    expect(state().activeLeafId).toBe(MAIN_LEAF_ID);
  });

  it("ignores a corrupt persisted layout", () => {
    storage.set(
      "httpc.editorLayout",
      JSON.stringify({
        v: 1,
        activeLeafId: "main",
        root: { type: "split", id: "s" },
      }),
    );
    state().restore(new Set(["a.http"]));
    expect(state().layout).toEqual(leaf(MAIN_LEAF_ID));
  });

  it("bumps id counters past restored leaves to avoid collisions", () => {
    storage.set(
      "httpc.editorLayout",
      JSON.stringify({
        v: 1,
        activeLeafId: "main",
        root: split("split-7", "horizontal", [
          leaf(MAIN_LEAF_ID, ["a.http"], "a.http"),
          leaf("leaf-7", ["b.http"], "b.http"),
        ]),
      }),
    );
    state().restore(new Set(["a.http", "b.http"]));
    // A fresh split must not reuse a restored id.
    state().splitLeaf("leaf-7", "right", "b.http");
    const root = state().layout;
    if (root.type !== "split") throw new Error("expected split");
    const ids = collectLeafIds(root);
    expect(ids).not.toContain("leaf-7");
    expect(ids).toEqual([MAIN_LEAF_ID, expect.stringMatching(/^leaf-\d+$/)]);
  });

  it("ignores a split request for a tab no window owns", () => {
    reset(leaf(MAIN_LEAF_ID, ["a.http"], "a.http"));
    state().splitLeaf(MAIN_LEAF_ID, "right", "ghost.http");
    expect(state().layout).toEqual(
      leaf(MAIN_LEAF_ID, ["a.http"], "a.http"),
    );
  });

  it("migrates tabs into the first leaf of a nested-split sibling", () => {
    reset(
      split("s1", "horizontal", [
        leaf(MAIN_LEAF_ID, ["a.http"], "a.http"),
        split("s2", "vertical", [
          leaf("leaf-x", ["b.http"], "b.http"),
          leaf("leaf-y", ["c.http"], "c.http"),
        ]),
      ]),
    );
    state().removeLeaf("leaf-x");
    const root = state().layout;
    if (root.type !== "split") throw new Error("expected split");
    expect(root.children[1]).toEqual(
      leaf("leaf-y", ["c.http", "b.http"], "c.http"),
    );
    expect(findLeafByPath(root, "b.http")?.id).toBe("leaf-y");
  });

  it("reorders to the start and end of the strip", () => {
    reset(leaf(MAIN_LEAF_ID, ["a", "b", "c"], "a"));
    state().reorderTab(MAIN_LEAF_ID, "c", "a", true);
    expect(state().layout).toEqual(
      leaf(MAIN_LEAF_ID, ["c", "a", "b"], "a"),
    );
    state().reorderTab(MAIN_LEAF_ID, "c", "b", false);
    expect(state().layout).toEqual(
      leaf(MAIN_LEAF_ID, ["a", "b", "c"], "a"),
    );
  });

  it("ignores reorders for an unknown target", () => {
    reset(leaf(MAIN_LEAF_ID, ["a", "b"], "a"));
    state().reorderTab(MAIN_LEAF_ID, "a", "ghost", false);
    expect(state().layout).toEqual(leaf(MAIN_LEAF_ID, ["a", "b"], "a"));
  });

  it("moves a tab to a specific index in the target window", () => {
    reset(
      split("s1", "horizontal", [
        leaf(MAIN_LEAF_ID, ["a.http"], "a.http"),
        leaf("leaf-x", ["c.http", "d.http"], "c.http"),
      ]),
    );
    state().moveTab(MAIN_LEAF_ID, "a.http", "leaf-x", 0);
    const root = state().layout;
    if (root.type !== "split") throw new Error("expected split");
    expect(root.children[1]).toEqual(
      leaf("leaf-x", ["a.http", "c.http", "d.http"], "a.http"),
    );
  });

  it("rejects a payload with an unknown version", () => {
    storage.set(
      "httpc.editorLayout",
      JSON.stringify({
        v: 99,
        activeLeafId: MAIN_LEAF_ID,
        root: leaf(MAIN_LEAF_ID, ["a.http"], "a.http"),
      }),
    );
    state().restore(new Set(["a.http"]));
    expect(state().layout).toEqual(leaf(MAIN_LEAF_ID));
  });

  it("clamps a bad ratio from the persisted payload", () => {
    storage.set(
      "httpc.editorLayout",
      JSON.stringify({
        v: 1,
        activeLeafId: MAIN_LEAF_ID,
        root: split("s1", "horizontal", [
          leaf(MAIN_LEAF_ID, ["a.http"], "a.http"),
          leaf("leaf-x", ["b.http"], "b.http"),
        ], 5),
      }),
    );
    state().restore(new Set(["a.http", "b.http"]));
    expect((state().layout as EditorSplit).ratio).toBe(0.95);
  });

  it("keeps the current window when nothing is persisted", () => {
    reset(leaf(MAIN_LEAF_ID, ["a.http"], "a.http"));
    state().restore(new Set(["a.http"]));
    expect(state().layout).toEqual(
      leaf(MAIN_LEAF_ID, ["a.http"], "a.http"),
    );
    expect(state().activeLeafId).toBe(MAIN_LEAF_ID);
  });
});

describe("tree helpers", () => {
  it("maps drop zones to split directions", () => {
    expect(zoneToDirection("left")).toBe("horizontal");
    expect(zoneToDirection("right")).toBe("horizontal");
    expect(zoneToDirection("top")).toBe("vertical");
    expect(zoneToDirection("bottom")).toBe("vertical");
    expect(zoneToDirection("move")).toBe("horizontal");
  });

  it("maps pointer fractions to split zones", () => {
    // Corners prefer the horizontal band.
    expect(zoneFromRatios(0.1, 0.1)).toBe("left");
    expect(zoneFromRatios(0.9, 0.9)).toBe("right");
    expect(zoneFromRatios(0.1, 0.9)).toBe("left");
    // Edge bands on each axis.
    expect(zoneFromRatios(0.1, 0.5)).toBe("left");
    expect(zoneFromRatios(0.5, 0.1)).toBe("top");
    expect(zoneFromRatios(0.9, 0.5)).toBe("right");
    expect(zoneFromRatios(0.5, 0.9)).toBe("bottom");
    // The middle 60% moves the tab into this window.
    expect(zoneFromRatios(0.5, 0.5)).toBe("move");
    // Exact band edges fall through to the next test.
    expect(zoneFromRatios(0.2, 0.5)).toBe("move");
    expect(zoneFromRatios(0.8, 0.5)).toBe("move");
    expect(zoneFromRatios(0.5, 0.2)).toBe("move");
    expect(zoneFromRatios(0.5, 0.8)).toBe("move");
  });

  it("finds leaves, siblings and the first leaf", () => {
    const tree = split("s1", "horizontal", [
      leaf(MAIN_LEAF_ID, ["a"]),
      split("s2", "vertical", [leaf("leaf-x", ["b"]), leaf("leaf-y", ["c"])]),
    ]);
    expect(findLeaf(tree, "leaf-y")?.tabs).toEqual(["c"]);
    expect(findSiblingNode(tree, "leaf-x")?.type).toBe("leaf");
    expect(findSiblingNode(tree, MAIN_LEAF_ID)?.type).toBe("split");
    expect(findSiblingNode(tree, "missing")).toBeNull();
    expect(firstLeaf(tree.children[1])).toEqual(leaf("leaf-x", ["b"]));
  });
});
