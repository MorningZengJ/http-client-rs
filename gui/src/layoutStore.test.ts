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
