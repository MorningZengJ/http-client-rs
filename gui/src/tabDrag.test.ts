import { beforeEach, describe, expect, it, vi } from "vitest";
import type { HitElement, PointerHit } from "./tabDrag";

// The layout store persists to localStorage; stub it before the dynamic
// import (same pattern as layout.test.ts / editorLayout.test.ts).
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

const { resolvePreview, applyDrop } = await import("./tabDrag");
const { useEditorLayout, MAIN_LEAF_ID, findLeafByPath } = await import(
  "./editorLayout"
);

type EditorNode = import("./editorLayout").EditorNode;
type EditorLeaf = import("./editorLayout").EditorLeaf;
type EditorSplit = import("./editorLayout").EditorSplit;
type SplitZone = import("./editorLayout").SplitZone;

/**
 * Minimal element stand-in: a parent chain with the three data
 * attributes the hit test reads. Enough to exercise resolvePreview's
 * decision logic without a DOM environment.
 */
class FakeEl {
  dataset: Record<string, string | undefined> = {};
  rect: { left: number; top: number; width: number; height: number } = {
    left: 0,
    top: 0,
    width: 1000,
    height: 600,
  };
  parent: FakeEl | null;

  constructor(parent: FakeEl | null = null) {
    this.parent = parent;
  }

  closest(selector: string): FakeEl | null {
    let node: FakeEl | null = this;
    while (node) {
      if (matches(node, selector)) return node;
      node = node.parent;
    }
    return null;
  }

  getBoundingClientRect() {
    return this.rect;
  }
}

function matches(node: FakeEl, selector: string): boolean {
  if (selector === "[data-leaf-strip]") return node.dataset.leafStrip != null;
  if (selector === "[data-leaf-editor]") return node.dataset.leafEditor != null;
  if (selector === "[data-tab-path]") return node.dataset.tabPath != null;
  return false;
}

function hit(el: HitElement | null, x: number, y: number): PointerHit {
  return { el, x, y };
}

/** Fixture: a source strip (leaf-a: a.http dragged, b.http) and a
 *  target window (leaf-b: editor area 1000x600 + its own strip). */
function fixture() {
  const stripA = new FakeEl();
  stripA.dataset.leafStrip = "leaf-a";
  const tabA = new FakeEl(stripA);
  tabA.dataset.tabPath = "a.http";
  tabA.rect = { left: 0, top: 0, width: 120, height: 30 };
  const tabB = new FakeEl(stripA);
  tabB.dataset.tabPath = "b.http";
  tabB.rect = { left: 120, top: 0, width: 120, height: 30 };

  const stripB = new FakeEl();
  stripB.dataset.leafStrip = "leaf-b";
  const areaB = new FakeEl();
  areaB.dataset.leafEditor = "leaf-b";
  areaB.rect = { left: 0, top: 0, width: 1000, height: 600 };

  return { stripA, tabA, tabB, stripB, areaB };
}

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
): EditorSplit => ({ type: "split", id, direction, ratio: 0.5, children });

function reset(root: EditorNode) {
  useEditorLayout.setState({
    layout: root,
    activeLeafId: MAIN_LEAF_ID,
    drag: null,
    preview: null,
  });
}

const state = () => useEditorLayout.getState();

beforeEach(() => {
  storage.clear();
  reset(leaf(MAIN_LEAF_ID));
});

describe("tab drag hit testing", () => {
  const fixtureEls = fixture();

  it("moves the tab when dropped on another window's strip", () => {
    const preview = resolvePreview(
      hit(fixtureEls.stripB, 500, 15),
      "leaf-a",
      "a.http",
    );
    expect(preview).toEqual({
      kind: "split",
      leafId: "leaf-b",
      zone: "move",
    });
  });

  it("reorders before the target tab", () => {
    // Tab b.http spans x 120..240; the midpoint is 180.
    const preview = resolvePreview(
      hit(fixtureEls.tabB, 150, 15),
      "leaf-a",
      "a.http",
    );
    expect(preview).toEqual({
      kind: "reorder",
      leafId: "leaf-a",
      targetPath: "b.http",
      before: true,
    });
  });

  it("reorders after the target tab", () => {
    const preview = resolvePreview(
      hit(fixtureEls.tabB, 200, 15),
      "leaf-a",
      "a.http",
    );
    expect(preview).toEqual({
      kind: "reorder",
      leafId: "leaf-a",
      targetPath: "b.http",
      before: false,
    });
  });

  it("ignores a drop on the dragged tab itself", () => {
    const preview = resolvePreview(
      hit(fixtureEls.tabA, 60, 15),
      "leaf-a",
      "a.http",
    );
    expect(preview).toBeNull();
  });

  it("ignores a drop on the strip's empty area", () => {
    const preview = resolvePreview(
      hit(fixtureEls.stripA, 500, 15),
      "leaf-a",
      "a.http",
    );
    expect(preview).toBeNull();
  });

  it("splits left/right on the horizontal edge bands", () => {
    const left = resolvePreview(hit(fixtureEls.areaB, 50, 300), "leaf-a", "a");
    const right = resolvePreview(
      hit(fixtureEls.areaB, 950, 300),
      "leaf-a",
      "a",
    );
    expect(left).toEqual({ kind: "split", leafId: "leaf-b", zone: "left" });
    expect(right).toEqual({ kind: "split", leafId: "leaf-b", zone: "right" });
  });

  it("splits top/bottom on the vertical edge bands", () => {
    const top = resolvePreview(hit(fixtureEls.areaB, 500, 30), "leaf-a", "a");
    const bottom = resolvePreview(
      hit(fixtureEls.areaB, 500, 570),
      "leaf-a",
      "a",
    );
    expect(top).toEqual({ kind: "split", leafId: "leaf-b", zone: "top" });
    expect(bottom).toEqual({
      kind: "split",
      leafId: "leaf-b",
      zone: "bottom",
    });
  });

  it("moves the tab when dropped in the middle of another window", () => {
    const preview = resolvePreview(
      hit(fixtureEls.areaB, 500, 300),
      "leaf-a",
      "a",
    );
    expect(preview).toEqual({
      kind: "split",
      leafId: "leaf-b",
      zone: "move",
    });
  });

  it("produces no preview outside every window", () => {
    expect(resolvePreview(hit(null, 500, 300), "leaf-a", "a")).toBeNull();
    // An element that belongs to neither a strip nor an editor area.
    expect(
      resolvePreview(hit(new FakeEl(), 500, 300), "leaf-a", "a"),
    ).toBeNull();
  });
});

describe("tab drag drop dispatch", () => {
  it("applies a reorder drop within the source strip", () => {
    reset(leaf(MAIN_LEAF_ID, ["a.http", "b.http"], "a.http"));
    applyDrop(
      { fromLeafId: MAIN_LEAF_ID, path: "a.http", x: 0, y: 0 },
      {
        kind: "reorder",
        leafId: MAIN_LEAF_ID,
        targetPath: "b.http",
        before: false,
      },
    );
    expect(state().layout).toEqual(
      leaf(MAIN_LEAF_ID, ["b.http", "a.http"], "a.http"),
    );
  });

  it("applies a split drop onto another window's edge", () => {
    reset(
      split("s1", "horizontal", [
        leaf(MAIN_LEAF_ID, ["a.http"], "a.http"),
        leaf("leaf-x", ["b.http"], "b.http"),
      ]),
    );
    applyDrop(
      { fromLeafId: MAIN_LEAF_ID, path: "a.http", x: 0, y: 0 },
      { kind: "split", leafId: "leaf-x", zone: "left" },
    );
    const root = state().layout;
    if (root.type !== "split") throw new Error("expected split");
    // a.http moved from main into a new left pane of leaf-x.
    expect(findLeafByPath(root, "a.http")?.tabs).toEqual(["a.http"]);
    expect(findLeafByPath(root, "a.http")?.id).not.toBe(MAIN_LEAF_ID);
  });

  it("applies a move drop into another window", () => {
    reset(
      split("s1", "horizontal", [
        leaf(MAIN_LEAF_ID, ["a.http"], "a.http"),
        leaf("leaf-x", ["b.http"], "b.http"),
      ]),
    );
    applyDrop(
      { fromLeafId: MAIN_LEAF_ID, path: "a.http", x: 0, y: 0 },
      { kind: "split", leafId: "leaf-x", zone: "move" },
    );
    const root = state().layout;
    if (root.type !== "split") throw new Error("expected split");
    expect(root.children[1]).toEqual(
      leaf("leaf-x", ["b.http", "a.http"], "a.http"),
    );
    expect(state().activeLeafId).toBe("leaf-x");
  });

  it("does nothing for a cancelled drop", () => {
    reset(leaf(MAIN_LEAF_ID, ["a.http"], "a.http"));
    applyDrop({ fromLeafId: MAIN_LEAF_ID, path: "a.http", x: 0, y: 0 }, null);
    expect(state().layout).toEqual(
      leaf(MAIN_LEAF_ID, ["a.http"], "a.http"),
    );
  });

  it("ignores a reorder preview from a different strip", () => {
    // A reorder preview for another leaf can never legitimately occur,
    // but the dispatch must not act on it.
    reset(
      split("s1", "horizontal", [
        leaf(MAIN_LEAF_ID, ["a.http"], "a.http"),
        leaf("leaf-x", ["b.http"], "b.http"),
      ]),
    );
    applyDrop(
      { fromLeafId: MAIN_LEAF_ID, path: "a.http", x: 0, y: 0 },
      { kind: "reorder", leafId: "leaf-x", targetPath: "b.http", before: true },
    );
    expect(state().layout).toEqual(
      split("s1", "horizontal", [
        leaf(MAIN_LEAF_ID, ["a.http"], "a.http"),
        leaf("leaf-x", ["b.http"], "b.http"),
      ]),
    );
  });

  it("covers every split zone through applyDrop", () => {
    for (const zone of ["left", "right", "top", "bottom"] as SplitZone[]) {
      reset(leaf(MAIN_LEAF_ID, ["a.http"], "a.http"));
      applyDrop(
        { fromLeafId: MAIN_LEAF_ID, path: "a.http", x: 0, y: 0 },
        { kind: "split", leafId: MAIN_LEAF_ID, zone },
      );
      const root = state().layout;
      expect(root.type).toBe("split");
      if (root.type === "split") {
        expect(root.direction).toBe(
          zone === "left" || zone === "right" ? "horizontal" : "vertical",
        );
      }
    }
  });
});
