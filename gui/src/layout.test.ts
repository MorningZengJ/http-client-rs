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

// A v2 payload from before `history` was merged into `response`:
// History lived in bottomLeft, Exchange in bottomRight, as separate tools.
function preMergePayload(
  overrides: {
    zones?: Record<string, string[]>;
    visible?: Record<string, boolean>;
    zoneSize?: { left: number | null; right: number | null; bottom: number | null };
  } = {},
): Record<string, unknown> {
  const base = defaultLayout();
  const zones: Record<string, string[]> = {
    ...base.zones,
    bottomLeft: ["history"],
    bottomRight: ["response"],
    ...overrides.zones,
  };
  return {
    v: 2,
    zones,
    visible: {
      workspace: true,
      requests: true,
      response: true,
      notifications: false,
      history: true,
      ...overrides.visible,
    },
    edgeSize: base.edgeSize,
    zoneSize: overrides.zoneSize ?? base.zoneSize,
    stackSize: { history: 200, response: 300 },
  };
}

describe("layout persistence fields", () => {
  it("sanitize rejects the never-shipped v1 shape", () => {
    // v1 payloads must fall back to defaults, not be migrated. The
    // migration code was deleted; keep this guard so re-adding a legacy
    // branch is a deliberate decision.
    expect(
      sanitize({
        v: 1,
        edges: { left: ["workspace"], right: ["response"], bottom: [] },
      }),
    ).toBeNull();
  });

  it("sanitize fills defaults for an old v2 payload", () => {
    const clean = sanitize(oldPayload());
    expect(clean).not.toBeNull();
    expect(clean!.v).toBe(2);
    expect(clean!.reqView).toBe("headers");
    expect(clean!.respView).toBe("body");
    expect(clean!.reqCollapsed).toBe(false);
    expect(clean!.respCollapsed).toBe(false);
    expect(clean!.sectionSize).toBeNull();
    expect(clean!.historySize).toBeNull();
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
        respView: "cookies",
        reqView: "cookies",
        reqCollapsed: true,
        respCollapsed: false,
        sectionSize: 200,
      },
      new Set(["b", "a"]),
    );
    expect(out.expandedPaths).toEqual(["a", "b"]);
    expect(out.respView).toBe("cookies");
    expect(out.reqView).toBe("cookies");
    expect(out.reqCollapsed).toBe(true);
    expect(out.respCollapsed).toBe(false);
    expect(out.sectionSize).toBe(200);
    expect(out.v).toBe(2);
  });

  it("a persisted response logs view falls back to body after the tab moved to the console", () => {
    const clean = sanitize({ ...oldPayload(), respView: "logs" });
    expect(clean!.respView).toBe("body");
  });

  it("round-trips defaultLayout through persistOf + sanitize", () => {
    const clean = sanitize(persistOf(defaultLayout(), new Set(["x"])));
    expect(clean).toEqual({ ...defaultLayout(), expandedPaths: ["x"] });
  });
});

describe("history → response merge migration", () => {
  it("docks the default merged Exchange window bottomLeft", () => {
    const d = defaultLayout();
    expect(d.zones.bottomLeft).toEqual(["response"]);
    // The script console now docks bottomRight by default — what this
    // migration cares about is that `response` is NOT left there.
    expect(d.zones.bottomRight).not.toContain("response");
    expect("history" in d.visible).toBe(false);
    expect(d.historySize).toBeNull();
  });

  it("migrates the standard pre-merge layout to bottomLeft", () => {
    const clean = sanitize(preMergePayload())!;
    expect(clean).not.toBeNull();
    expect(clean.zones.bottomLeft).toEqual(["response"]);
    expect(clean.zones.bottomRight).not.toContain("response");
    expect(clean.visible.response).toBe(true);
    expect("history" in clean.visible).toBe(false);
    expect(Object.values(clean.zones).flat()).not.toContain("history");
    expect(clean.stackSize).toEqual({ response: 300 });
  });

  it("keeps a user-customized response zone", () => {
    const clean = sanitize(
      preMergePayload({
        zones: { bottomLeft: ["history"], bottomRight: [], rightTop: ["response"] },
      }),
    )!;
    expect(clean.zones.rightTop).toEqual(["response"]);
    expect(clean.zones.bottomLeft).toEqual([]);
  });

  it("does not relocate into an occupied bottomLeft", () => {
    const clean = sanitize(
      preMergePayload({
        zones: {
          leftBottom: [],
          bottomLeft: ["history", "requests"],
          bottomRight: ["response"],
        },
      }),
    )!;
    expect(clean.zones.bottomLeft).toEqual(["requests"]);
    // The payload keeps `response` bottomRight; the introduced script
    // console and stream panel append to the same default zone behind it.
    expect(clean.zones.bottomRight).toEqual(["response", "console", "streams"]);
  });

  it("reveals the merged window when only history was visible", () => {
    const clean = sanitize(preMergePayload({ visible: { response: false, history: true } }))!;
    expect(clean.visible.response).toBe(true);
  });

  it("reveals response and hides its zone-mate when history was the only visible tool", () => {
    const clean = sanitize(
      preMergePayload({
        zones: {
          leftTop: ["workspace"],
          leftBottom: [],
          rightTop: ["response", "notifications"],
          rightBottom: [],
          bottomLeft: ["history"],
          bottomRight: [],
        },
        visible: {
          workspace: true,
          requests: false,
          response: false,
          notifications: true,
          history: true,
        },
      }),
    )!;
    expect(clean.visible.response).toBe(true);
    expect(clean.visible.notifications).toBe(false);
  });

  it("keeps the merged window hidden when both old tools were hidden", () => {
    const clean = sanitize(preMergePayload({ visible: { response: false, history: false } }))!;
    expect(clean.visible.response).toBe(false);
  });

  it("preserves edge/zone sizes through the migration", () => {
    const p = preMergePayload({
      zoneSize: { left: null, right: null, bottom: 500 },
    });
    (p as Record<string, unknown>).edgeSize = { left: 300, right: 400, bottom: 480 };
    const clean = sanitize(p)!;
    expect(clean.zoneSize.bottom).toBe(500);
    expect(clean.edgeSize).toEqual({ left: 300, right: 400, bottom: 480 });
  });

  it("still reveals response for the legacy request-only payload", () => {
    const clean = sanitize(
      preMergePayload({
        zones: { bottomLeft: [], bottomRight: ["response"] },
        visible: { response: false, history: false, request: true },
      }),
    )!;
    expect(clean.visible.response).toBe(true);
  });

  it("rounds historySize and rejects invalid values", () => {
    expect(sanitize({ ...oldPayload(), historySize: 333.6 })!.historySize).toBe(334);
    for (const bad of [0, -5, "320", Number.NaN]) {
      expect(sanitize({ ...oldPayload(), historySize: bad })!.historySize).toBeNull();
    }
  });

  it("persists historySize through persistOf", () => {
    const out = persistOf({ ...defaultLayout(), historySize: 320 }, new Set());
    expect(out.historySize).toBe(320);
    expect(sanitize(out)!.historySize).toBe(320);
  });
});
