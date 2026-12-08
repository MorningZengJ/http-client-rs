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

const {
  defaultLayout,
  sanitize,
  persistOf,
  clamp,
  edgeTools,
  edgeTotal,
  reclampSizes,
  hitZone,
  dropZoneRects,
} = await import("./layout");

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

describe("edge geometry and drop targets", () => {
  it("clamps values to the supplied bounds", () => {
    expect(clamp(5, 10, 20)).toBe(10);
    expect(clamp(25, 10, 20)).toBe(20);
    expect(clamp(15, 10, 20)).toBe(15);
    expect(clamp(15, 20, 10)).toBe(20);
  });

  it("lists edge tools and computes the occupied width/height", () => {
    const base = defaultLayout();
    expect(edgeTools(base, "left")).toEqual([...base.zones.leftTop, ...base.zones.leftBottom]);

    const hidden = {
      ...base,
      visible: Object.fromEntries(
        Object.keys(base.visible).map((id) => [id, false]),
      ) as unknown as typeof base.visible,
    };
    expect(edgeTotal(hidden, "left")).toBe(26);

    const shown = { ...base, visible: { ...base.visible } };
    for (const id of edgeTools(shown, "left")) shown.visible[id] = true;
    expect(edgeTotal(shown, "left")).toBe(26 + shown.edgeSize.left);
    expect(edgeTotal({ ...shown, edgeSize: { ...shown.edgeSize, bottom: 300 } }, "bottom")).toBe(
      300,
    );
  });

  it("prefers the bottom strip, then left and right zones", () => {
    const rect = (x: number, y: number, w = 10, h = 10) => ({ x, y, w, h });
    const rects = {
      leftTop: rect(0, 0),
      leftBottom: rect(0, 10),
      rightTop: rect(20, 0),
      rightBottom: rect(20, 10),
      bottomLeft: rect(0, 20, 15, 5),
      bottomRight: rect(15, 20, 15, 5),
    };
    expect(hitZone(rects, 5, 21)).toBe("bottomLeft");
    expect(hitZone(rects, 20, 21)).toBe("bottomRight");
    expect(hitZone(rects, 5, 5)).toBe("leftTop");
    expect(hitZone(rects, 25, 5)).toBe("rightTop");
    expect(hitZone(rects, 100, 100)).toBeNull();
  });

  it("tiles the viewport and keeps the corners on the bottom strip", () => {
    vi.stubGlobal("document", {
      querySelector: (selector: string) =>
        selector === ".app-body"
          ? {
              getBoundingClientRect: () => ({
                left: 0,
                top: 0,
                right: 1200,
                bottom: 800,
                width: 1200,
                height: 800,
              }),
            }
          : null,
    });

    const rects = dropZoneRects(defaultLayout().edgeSize);
    expect(rects).not.toBeNull();
    if (!rects) return;
    expect(rects.leftTop.w).toBe(274);
    expect(rects.rightTop.w).toBe(442);
    expect(hitZone(rects, 5, 790)).toBe("bottomLeft");
    expect(hitZone(rects, 1190, 790)).toBe("bottomRight");
    expect(hitZone(rects, 5, 10)).toBe("leftTop");
  });

  it("uses the live divider between zones when the panes exist", () => {
    const body = {
      getBoundingClientRect: () => ({
        left: 0,
        top: 0,
        right: 1200,
        bottom: 800,
        width: 1200,
        height: 800,
      }),
    };
    const zone = (x: number, y: number) => ({
      getBoundingClientRect: () => ({ x, y, width: 10, height: 10 }),
    });
    vi.stubGlobal("document", {
      querySelector: (selector: string) => {
        if (selector === ".app-body") return body;
        if (selector.includes("leftTop")) return zone(0, 300);
        if (selector.includes("leftBottom")) return zone(0, 250);
        if (selector.includes("rightTop")) return zone(700, 0);
        if (selector.includes("rightBottom")) return zone(900, 300);
        if (selector.includes("bottomLeft")) return zone(400, 780);
        if (selector.includes("bottomRight")) return zone(800, 780);
        return null;
      },
    });

    const rects = dropZoneRects({ left: 248, right: 416, bottom: 480 })!;
    // The split follows the rendered divider instead of the midpoint.
    expect(rects.leftTop.h).toBe(250);
    expect(rects.rightTop.h).toBe(300);
    expect(rects.bottomLeft.w).toBe(800);
  });
});

describe("sanitize and reclamp edge cases", () => {
  it("rejects non-object payloads and non-array zone lists", () => {
    expect(sanitize(null)).toBeNull();
    expect(sanitize("nope")).toBeNull();
    expect(sanitize({ v: 1, zones: {} })).toBeNull();

    const clean = sanitize({
      ...oldPayload(),
      zones: {
        leftTop: "nope",
        leftBottom: [],
        rightTop: [],
        rightBottom: [],
        bottomLeft: [],
        bottomRight: [],
      },
    });
    expect(clean).not.toBeNull();
    // Every tool returns to its default zone because none were usable.
    expect(clean!.zones).toEqual(defaultLayout().zones);
  });

  it("returns zero occupied width for an edge without tools", () => {
    const empty = {
      zones: {
        leftTop: [],
        leftBottom: [],
        rightTop: [],
        rightBottom: [],
        bottomLeft: [],
        bottomRight: [],
      },
    } as unknown as Parameters<typeof edgeTotal>[0];
    expect(edgeTotal(empty, "left")).toBe(0);
  });

  it("clamps every stored size against the window", () => {
    const p = {
      ...defaultLayout(),
      visible: { ...defaultLayout().visible, notifications: true },
      edgeSize: { left: 5000, right: 5000, bottom: 5000 },
      zoneSize: { left: 5000, right: 5000, bottom: 5000 },
    };
    const out = reclampSizes(p);
    expect(out.edgeSize.left).toBeLessThan(5000);
    expect(out.edgeSize.right).toBeLessThan(5000);
    expect(out.edgeSize.bottom).toBeLessThan(5000);
    expect(out.zoneSize.left).toBeLessThan(5000);
    expect(out.zoneSize.right).toBeLessThan(5000);
    expect(out.zoneSize.bottom).toBeLessThan(5000);
  });
});
