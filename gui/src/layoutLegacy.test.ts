// @vitest-environment node
import { describe, expect, it, vi } from "vitest";

// Seed the pre-dock keys before importing the layout store: the migration
// runs once at module init and removes them.
const storage = new Map<string, string>();
storage.set("httpc.splitLeft", "300");
storage.set("httpc.splitRight", "400");
storage.set("httpc.splitBottom", "not-a-number");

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

describe("legacy split-key migration", () => {
  it("folds valid split keys into the layout and drops them", () => {
    const state = useLayout.getState();
    expect(state.edgeSize.left).toBe(300);
    expect(state.edgeSize.right).toBe(400);
    expect(state.zoneSize.left).toBeNull();

    for (const key of ["httpc.splitLeft", "httpc.splitRight", "httpc.splitBottom"]) {
      expect(storage.has(key)).toBe(false);
    }

    const persisted = JSON.parse(storage.get("httpc.layout") ?? "{}") as {
      v?: number;
      edgeSize?: { left?: number; right?: number };
    };
    expect(persisted.v).toBe(2);
    expect(persisted.edgeSize?.left).toBe(300);
    expect(persisted.edgeSize?.right).toBe(400);
  });
});
