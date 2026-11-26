import { describe, expect, it, vi } from "vitest";

// layout.ts has a module-level zustand create() that reads localStorage
// and window on import, so stub both before the dynamic import.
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

const { defaultLayout, sanitize, persistOf } = await import("./layout");

// A v2 payload WITHOUT the new fields, as an older build would have
// written it.
function oldPayload() {
  const base = defaultLayout();
  return {
    v: 2 as const,
    zones: base.zones,
    visible: base.visible,
    edgeSize: base.edgeSize,
    zoneSize: base.zoneSize,
    stackSize: {},
  };
}

describe("layout persistence fields", () => {
  it("sanitize fills defaults for an old v2 payload", () => {
    const clean = sanitize(oldPayload());
    expect(clean).not.toBeNull();
    expect(clean!.v).toBe(2);
    expect(clean!.reqView).toBe("headers");
    expect(clean!.respView).toBe("body");
    expect(clean!.reqCollapsed).toBe(false);
    expect(clean!.respCollapsed).toBe(false);
    expect(clean!.sectionSize).toBeNull();
    expect(clean!.expandedPaths).toEqual([]);
    expect(clean!.zones).toEqual(defaultLayout().zones);
    expect(clean!.edgeSize).toEqual(defaultLayout().edgeSize);
  });

  it("sanitize falls back on invalid enum values", () => {
    const clean = sanitize({
      ...oldPayload(),
      reqView: "bogus",
      respView: 42,
    });
    expect(clean!.reqView).toBe("headers");
    expect(clean!.respView).toBe("body");
  });

  it("sanitize dedupes/filters/sorts expandedPaths and rounds sectionSize", () => {
    const clean = sanitize({
      ...oldPayload(),
      expandedPaths: ["a", "b", 42, "a", ""],
      sectionSize: 320.6,
    });
    expect(clean!.expandedPaths).toEqual(["a", "b"]);
    expect(clean!.sectionSize).toBe(321);
  });

  it("persistOf serializes the new fields and the expanded Set", () => {
    const out = persistOf(
      {
        ...defaultLayout(),
        respView: "logs",
        reqView: "cookies",
        reqCollapsed: true,
        respCollapsed: false,
        sectionSize: 200,
      },
      new Set(["b", "a"]),
    );
    expect(out.expandedPaths).toEqual(["a", "b"]);
    expect(out.respView).toBe("logs");
    expect(out.reqView).toBe("cookies");
    expect(out.reqCollapsed).toBe(true);
    expect(out.respCollapsed).toBe(false);
    expect(out.sectionSize).toBe(200);
    expect(out.v).toBe(2);
  });

  it("round-trips defaultLayout through persistOf + sanitize", () => {
    const clean = sanitize(persistOf(defaultLayout(), new Set(["x"])));
    expect(clean).toEqual({ ...defaultLayout(), expandedPaths: ["x"] });
  });
});
