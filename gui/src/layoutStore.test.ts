// @vitest-environment node
import { afterEach, describe, expect, it, vi } from "vitest";

// The layout store reads localStorage and window at module init; stub both
// before the dynamic import (same shape as layout.test.ts).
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
vi.stubGlobal("window", { innerWidth: 1200, innerHeight: 800 });

const { useLayout } = await import("./layout");

const persisted = () => JSON.parse(storage.get("httpc.layout") ?? "{}");

afterEach(() => {
  vi.useRealTimers();
});

describe("coalesced layout persistence", () => {
  it("coalesces rapid size changes into one write", () => {
    vi.useFakeTimers();
    useLayout.getState().setEdgeSize("left", 300);
    useLayout.getState().setEdgeSize("left", 320);

    expect(persisted().edgeSize.left).not.toBe(320);
    vi.advanceTimersByTime(49);
    expect(persisted().edgeSize.left).not.toBe(320);
    vi.advanceTimersByTime(1);
    expect(persisted().edgeSize.left).toBe(320);
  });

  it("persistLayout flushes a pending write immediately", () => {
    vi.useFakeTimers();
    useLayout.getState().setEdgeSize("right", 380);
    useLayout.getState().persistLayout();

    expect(persisted().edgeSize.right).toBe(380);
    // Nothing is left scheduled, so a later tick cannot rewrite stale data.
    useLayout.getState().setEdgeSize("right", 390, false);
    vi.advanceTimersByTime(100);
    expect(persisted().edgeSize.right).toBe(380);
  });

  it("flushes when a tool drag ends", () => {
    useLayout.setState({
      drag: { id: "console", x: 0, y: 0, zone: "leftTop", rects: null },
    });

    useLayout.getState().endDrag();

    expect(useLayout.getState().drag).toBeNull();
    expect(useLayout.getState().zones.leftTop).toContain("console");
    const saved = persisted();
    expect(saved.zones.leftTop).toContain("console");
    expect(saved.visible.console).toBe(true);
  });

  it("expands paths once and keeps them collapsible", () => {
    vi.useFakeTimers();
    useLayout.getState().expandPaths(["C:/ws", "C:/ws/sub"]);
    useLayout.getState().expandPaths(["C:/ws"]);

    expect([...useLayout.getState().treeExpanded]).toEqual(["C:/ws", "C:/ws/sub"]);
    vi.advanceTimersByTime(50);
    expect(persisted().expandedPaths).toEqual(["C:/ws", "C:/ws/sub"]);

    useLayout.getState().toggleTreeExpanded("C:/ws/sub");
    expect(useLayout.getState().treeExpanded.has("C:/ws/sub")).toBe(false);
  });
});

describe("layout tool placement boundaries", () => {
  const state = () => useLayout.getState();

  it("reveals a tool and hides its zone-mates", () => {
    const current = state();
    const zone = current.zones.leftTop;
    expect(zone.length).toBeGreaterThan(1);
    const [first, second] = zone;
    useLayout.setState({
      visible: { ...current.visible, [first]: false, [second]: true },
    });

    state().toggleTool(first);

    expect(state().visible[first]).toBe(true);
    expect(state().visible[second]).toBe(false);
  });

  it("hides a tool without touching its zone-mates", () => {
    const current = state();
    const id = current.zones.leftTop[0];
    useLayout.setState({ visible: { ...current.visible, [id]: true } });

    state().hideTool(id);
    expect(state().visible[id]).toBe(false);
  });

  it("moves a tool between zones, clears its stack share and seeds the bottom edge", () => {
    const current = state();
    const id = current.zones.leftTop[0];
    useLayout.setState({
      edgeSize: { ...current.edgeSize, bottom: null },
      stackSize: { ...current.stackSize, [id]: 120 },
    });

    state().moveTool(id, "bottomLeft");

    const next = state();
    expect(next.zones.bottomLeft).toContain(id);
    expect(next.zones.leftTop).not.toContain(id);
    expect(next.edgeSize.bottom).toBe(480);
    expect(next.stackSize[id]).toBeUndefined();
    expect(next.visible[id]).toBe(true);
  });

  it("resets an edge size, its zone size and its stack shares", () => {
    const current = state();
    const id = current.zones.leftTop[0];
    useLayout.setState({
      edgeSize: { ...current.edgeSize, left: 999 },
      zoneSize: { ...current.zoneSize, left: 10 },
      stackSize: { ...current.stackSize, [id]: 50 },
    });

    state().resetEdge("left");

    expect(state().edgeSize.left).toBe(248);
    expect(state().zoneSize.left).toBeNull();
    expect(state().stackSize[id]).toBeUndefined();
  });

  it("sets and clears explicit sizes", () => {
    const current = state();
    const id = current.zones.leftTop[0];
    state().setEdgeSize("right", 333, false);
    expect(state().edgeSize.right).toBe(333);
    state().setZoneSize("right", 222, false);
    expect(state().zoneSize.right).toBe(222);
    state().clearZoneSize("right");
    expect(state().zoneSize.right).toBeNull();
    state().setStackSize(id, 77, false);
    expect(state().stackSize[id]).toBe(77);
    state().clearStackSize(id);
    expect(state().stackSize[id]).toBeUndefined();
  });

  it("keeps the request/response accordion from both collapsing", () => {
    useLayout.setState({ reqCollapsed: false, respCollapsed: true });
    state().toggleSection("request");
    expect(state().reqCollapsed).toBe(true);
    expect(state().respCollapsed).toBe(false);

    state().toggleSection("response");
    expect(state().respCollapsed).toBe(true);
    expect(state().reqCollapsed).toBe(false);
  });

  it("expands paths once and toggles individual paths", () => {
    useLayout.setState({ treeExpanded: new Set() });
    state().expandPaths(["a", "b"]);
    expect([...state().treeExpanded].sort()).toEqual(["a", "b"]);
    state().expandPaths(["a"]);
    expect([...state().treeExpanded].sort()).toEqual(["a", "b"]);

    state().toggleTreeExpanded("a");
    expect(state().treeExpanded.has("a")).toBe(false);
    state().toggleTreeExpanded("a");
    expect(state().treeExpanded.has("a")).toBe(true);
  });

  it("ignores drag updates without an active drag and clears one on end", () => {
    useLayout.setState({ drag: null });
    state().updateDrag(10, 10);
    expect(state().drag).toBeNull();

    vi.stubGlobal("document", { querySelector: () => null });
    useLayout.setState({ edgeSize: { left: 100, right: 100, bottom: null } });
    const id = state().zones.leftTop[0];
    state().beginDrag(id, 10, 10);
    expect(state().drag).toMatchObject({ id, x: 10, y: 10, zone: null });
    state().endDrag();
    expect(state().drag).toBeNull();
  });

  it("sizes and resets the bottom edge", () => {
    useLayout.setState({
      edgeSize: { left: 248, right: 416, bottom: 333 },
      zoneSize: { left: null, right: null, bottom: 120 },
    });
    state().setEdgeSize("bottom", 400, false);
    expect(state().edgeSize.bottom).toBe(400);

    state().resetEdge("bottom");
    expect(state().edgeSize.bottom).toBe(480);
    expect(state().zoneSize.bottom).toBeNull();
  });

  it("reclamps sizes against the window", () => {
    useLayout.setState({
      visible: { ...state().visible, notifications: true },
      edgeSize: { left: 5000, right: 5000, bottom: 5000 },
      zoneSize: { left: 5000, right: 5000, bottom: 5000 },
    });
    state().reclamp();
    expect(state().edgeSize.left).toBeLessThan(5000);
    expect(state().edgeSize.right).toBeLessThan(5000);
    expect(state().edgeSize.bottom).toBeLessThan(5000);
    expect(state().zoneSize.left).toBeLessThan(5000);
    expect(state().zoneSize.right).toBeLessThan(5000);
    expect(state().zoneSize.bottom).toBeLessThan(5000);
  });

  it("stores view modes and the section/history heights", () => {
    state().setRespView("cookies");
    expect(state().respView).toBe("cookies");
    state().setReqView("body");
    expect(state().reqView).toBe("body");

    state().setSectionSize(120.4, false);
    expect(state().sectionSize).toBe(120);
    state().clearSectionSize();
    expect(state().sectionSize).toBeNull();

    state().setHistorySize(88.6, false);
    expect(state().historySize).toBe(89);
    state().clearHistorySize();
    expect(state().historySize).toBeNull();
  });
});
