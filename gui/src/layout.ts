import { create } from "zustand";
import {
  IconBell,
  IconExchange,
  IconFolders,
  IconList,
  IconTerminal,
  type TablerIcon,
} from "@tabler/icons-react";

/**
 * IDEA-style tool-window layout: three dockable edges, each split into
 * TWO zones — left/right edges stack top+bottom, the bottom edge runs
 * left+right. That gives six dock zones (左上/左下/下左/下右/右上/右下).
 * The editor is always the center; the status bar is fixed chrome.
 */

export type ToolId =
  | "workspace"
  | "requests"
  | "response"
  | "notifications"
  | "console";
export type EdgeId = "left" | "right" | "bottom";
export type ZoneId =
  | "leftTop"
  | "leftBottom"
  | "rightTop"
  | "rightBottom"
  | "bottomLeft"
  | "bottomRight";

export const ZONES: ZoneId[] = [
  "leftTop",
  "leftBottom",
  "rightTop",
  "rightBottom",
  "bottomLeft",
  "bottomRight",
];
/** [first, second] = top/left zone then bottom/right zone of the edge. */
export const EDGE_ZONES: Record<EdgeId, [ZoneId, ZoneId]> = {
  left: ["leftTop", "leftBottom"],
  right: ["rightTop", "rightBottom"],
  bottom: ["bottomLeft", "bottomRight"],
};
export const ZONE_EDGE: Record<ZoneId, EdgeId> = {
  leftTop: "left",
  leftBottom: "left",
  rightTop: "right",
  rightBottom: "right",
  bottomLeft: "bottom",
  bottomRight: "bottom",
};
export const EDGE_LABELS = {
  left: "layout.edges.left",
  right: "layout.edges.right",
  bottom: "layout.edges.bottom",
} as const satisfies Record<EdgeId, string>;

export const ZONE_LABELS = {
  leftTop: "layout.zones.leftTop",
  leftBottom: "layout.zones.leftBottom",
  rightTop: "layout.zones.rightTop",
  rightBottom: "layout.zones.rightBottom",
  bottomLeft: "layout.zones.bottomLeft",
  bottomRight: "layout.zones.bottomRight",
} as const satisfies Record<ZoneId, string>;

/** Icon stripe width — sits outside --rail-left/--rail-right. */
export const STRIPE_W = 26;
/** Editor keeps at least this much room no matter how rails are dragged. */
export const EDITOR_MIN = 360;
export const EDGE_DEFAULTS = { left: 248, right: 416 } as const;
/**
 * Seeded edge height the first time a tool lands on the bottom edge.
 * Sized for Exchange (two stacked sections + summary) living there by
 * default — at the old 280 the response body collapsed to ~5px.
 */
export const BOTTOM_DEFAULT = 480;
/** Default px width of the History pane inside the merged Exchange window. */
export const HISTORY_DEFAULT_W = 280;
/** Smallest History pane width the splitter will produce (when room allows). */
export const HISTORY_MIN_W = 160;
/** Smallest Exchange width the splitter reserves; the History pane is capped to honor it. */
export const EXCHANGE_MIN_W = 220;
/** Width of the inner vertical splitters (matches .split-v.stack-inline). */
export const SPLITTER_W = 7;

export const clamp = (v: number, min: number, max: number) =>
  Math.min(Math.max(v, min), Math.max(min, max));

export const TOOLS = {
  workspace: {
    titleKey: "layout.tools.workspace",
    icon: IconFolders,
    defaultZone: "leftTop",
  },
  requests: {
    titleKey: "layout.tools.requests",
    icon: IconList,
    defaultZone: "leftBottom",
  },
  // `request` and `history` merged into `response` (HistoryExchangePanel:
  // history list left, exchange details right). Defaults to 下左.
  response: {
    titleKey: "layout.tools.exchange",
    icon: IconExchange,
    defaultZone: "bottomLeft",
  },
  // Event-log strip on the right edge. Hidden until the first unread
  // badge draws the user in (IDEA's Event Log convention).
  notifications: {
    titleKey: "layout.tools.notifications",
    icon: IconBell,
    defaultZone: "rightBottom",
  },
  // Script console (preview runs + failed-run buffers). Hidden until
  // the first "Run script" / failure reveals it (IDEA Run-window
  // convention).
  console: {
    titleKey: "layout.tools.console",
    icon: IconTerminal,
    defaultZone: "bottomRight",
  },
} as const satisfies Record<
  ToolId,
  { titleKey: string; icon: TablerIcon; defaultZone: ZoneId }
>;

export const TOOL_IDS = Object.keys(TOOLS) as ToolId[];

/** Tools that land hidden when a payload (or a fresh install) says nothing
 *  about them — discovered via the stripe unread badge instead of eating
 *  dock space up front. Explicit true/false in the payload still wins. */
const HIDDEN_BY_DEFAULT: readonly ToolId[] = ["notifications", "console"];
const isDefaultVisible = (id: ToolId) => !HIDDEN_BY_DEFAULT.includes(id);

const LS_LAYOUT = "httpc.layout";
/** Pre-dock keys; folded into `httpc.layout` once, then removed. */
const LEGACY_KEYS = ["httpc.splitLeft", "httpc.splitRight", "httpc.splitBottom"] as const;

export const REQ_VIEWS = ["headers", "body", "cookies"] as const;
export type ReqView = (typeof REQ_VIEWS)[number];
// Script `console.*` output lives in the console tool window, not the
// response inspector; a persisted "logs" value falls back to "body".
export const RESP_VIEWS = ["body", "headers", "cookies"] as const;
export type RespView = (typeof RESP_VIEWS)[number];

/** The subset that round-trips through localStorage. */
export interface LayoutPersist {
  v: 2;
  /** Array order = stack order within the zone = stripe icon order. */
  zones: Record<ZoneId, ToolId[]>;
  visible: Record<ToolId, boolean>;
  edgeSize: { left: number; right: number; bottom: number | null };
  /**
   * Explicit px share of the edge's SECOND zone (bottom zone on the
   * left/right edges, right zone on the bottom edge); null = natural.
   */
  zoneSize: { left: number | null; right: number | null; bottom: number | null };
  /** Explicit px share of one tool inside its zone's stack. */
  stackSize: Partial<Record<ToolId, number>>;
  /** Workspace tree paths explicitly expanded (array form of the
   *  runtime `treeExpanded` Set — Sets don't survive JSON). */
  expandedPaths?: string[];
  /** ResponsePanel tab. */
  respView?: RespView;
  /** RequestPanel tab. */
  reqView?: ReqView;
  /** ExchangePanel section collapse. */
  reqCollapsed?: boolean;
  respCollapsed?: boolean;
  /** px height of the Request section while both are expanded; null = natural. */
  sectionSize?: number | null;
  /**
   * px width of the History pane inside the merged Exchange window;
   * null = HISTORY_DEFAULT_W. The rendered width is additionally capped
   * by the live dock width (EXCHANGE_MIN_W + splitter always reserved).
   */
  historySize?: number | null;
}

export interface LayoutState extends LayoutPersist {
  /** WorkspaceTree expansion — runtime Set (persisted as expandedPaths). */
  treeExpanded: Set<string>;
  /** ResponsePanel tab. */
  respView: RespView;
  /** RequestPanel tab. */
  reqView: ReqView;
  /** ExchangePanel section collapse. */
  reqCollapsed: boolean;
  respCollapsed: boolean;
  /** px height of the Request section while both are expanded; null = natural. */
  sectionSize: number | null;
  /** px width of the History pane inside the merged Exchange window. */
  historySize: number | null;
  /** Live header/icon-drag state; null = not dragging. */
  drag: {
    id: ToolId;
    x: number;
    y: number;
    zone: ZoneId | null;
    /** Six drop-target rects captured at drag start; see dropZoneRects. */
    rects: DropRects | null;
  } | null;

  toggleTool: (id: ToolId) => void;
  /** Move a tool to a zone (append + show). Same zone = reorder to end. */
  moveTool: (id: ToolId, zone: ZoneId) => void;
  hideTool: (id: ToolId) => void;
  setEdgeSize: (edge: EdgeId, size: number, persist?: boolean) => void;
  setZoneSize: (edge: EdgeId, size: number, persist?: boolean) => void;
  clearZoneSize: (edge: EdgeId) => void;
  setStackSize: (id: ToolId, size: number, persist?: boolean) => void;
  /** Drop the explicit share → natural/content-driven sizing. */
  clearStackSize: (id: ToolId) => void;
  resetEdge: (edge: EdgeId) => void;
  /** Re-clamp sizes after a window resize so the editor keeps EDITOR_MIN. */
  reclamp: () => void;
  persistLayout: () => void;

  expandRoots: (paths: string[]) => void;
  toggleTreeExpanded: (path: string) => void;
  setRespView: (view: LayoutState["respView"]) => void;
  setReqView: (view: LayoutState["reqView"]) => void;
  /** Collapse/expand one ExchangePanel section. */
  toggleSection: (which: "request" | "response") => void;
  setSectionSize: (size: number, persist?: boolean) => void;
  clearSectionSize: () => void;
  /** px width of the History pane inside the merged Exchange window. */
  setHistorySize: (size: number, persist?: boolean) => void;
  clearHistorySize: () => void;

  beginDrag: (id: ToolId, x: number, y: number) => void;
  updateDrag: (x: number, y: number) => void;
  endDrag: () => void;
  cancelDrag: () => void;
}

const isToolId = (v: unknown): v is ToolId => typeof v === "string" && v in TOOLS;
const finite = (v: unknown, fallback: number) =>
  typeof v === "number" && Number.isFinite(v) && v > 0 ? v : fallback;
const oneOf = <T extends string>(v: unknown, allowed: readonly T[], fallback: T): T =>
  typeof v === "string" && (allowed as readonly string[]).includes(v)
    ? (v as T)
    : fallback;
const sanitizeExpandedPaths = (v: unknown): string[] =>
  Array.isArray(v)
    ? [...new Set(v.filter((x): x is string => typeof x === "string" && x.length > 0))].sort()
    : [];

export function defaultLayout(): LayoutPersist {
  return {
    v: 2,
    zones: {
      leftTop: ["workspace"],
      leftBottom: ["requests"],
      rightTop: [],
      rightBottom: ["notifications"],
      bottomLeft: ["response"],
      bottomRight: ["console"],
    },
    visible: {
      workspace: true,
      requests: true,
      response: true,
      notifications: false,
      console: false,
    },
    edgeSize: { left: EDGE_DEFAULTS.left, right: EDGE_DEFAULTS.right, bottom: null },
    zoneSize: { left: null, right: null, bottom: null },
    stackSize: {},
    expandedPaths: [],
    respView: "body",
    reqView: "headers",
    reqCollapsed: false,
    respCollapsed: false,
    sectionSize: null,
    historySize: null,
  };
}

/**
 * Fold legacy `httpc.split*` keys into a default layout: splitLeft/Right
 * → edge widths; splitBottom was the Requests height inside the left
 * rail → the left edge's bottom-zone share.
 */
function migrateLegacy(base: LayoutPersist): LayoutPersist {
  const out: LayoutPersist = {
    ...base,
    zones: { ...base.zones },
    visible: { ...base.visible },
    edgeSize: { ...base.edgeSize },
    zoneSize: { ...base.zoneSize },
    stackSize: { ...base.stackSize },
  };
  for (const key of LEGACY_KEYS) {
    const raw = localStorage.getItem(key);
    if (raw == null) continue;
    const n = Number(raw);
    if (Number.isFinite(n) && n > 0) {
      if (key === "httpc.splitLeft") out.edgeSize.left = n;
      else if (key === "httpc.splitRight") out.edgeSize.right = n;
      else out.zoneSize.left = n;
    }
    localStorage.removeItem(key);
  }
  return out;
}

/**
 * Convert the never-shipped v1 payload (3 edges, one stack each) into
 * the six-zone model: first tool of an edge → its top/left zone, the
 * rest → bottom/right zone. Keeps any arrangement the user already made.
 */
export function fromV1(parsed: Record<string, unknown>): LayoutPersist | null {
  const raw = parsed.edges;
  if (typeof raw !== "object" || raw === null) return null;
  const take = (v: unknown): ToolId[] =>
    Array.isArray(v) ? v.filter(isToolId) : [];
  const l = take((raw as Record<string, unknown>).left);
  const r = take((raw as Record<string, unknown>).right);
  const b = take((raw as Record<string, unknown>).bottom);

  const zones = {} as Record<ZoneId, ToolId[]>;
  const seen = new Set<ToolId>();
  const unique = (list: ToolId[]) => {
    const out: ToolId[] = [];
    for (const id of list) {
      if (!seen.has(id)) {
        seen.add(id);
        out.push(id);
      }
    }
    return out;
  };
  const lu = unique(l);
  const ru = unique(r);
  const bu = unique(b);
  zones.leftTop = lu.slice(0, 1);
  zones.leftBottom = lu.slice(1);
  zones.rightTop = ru.slice(0, 1);
  zones.rightBottom = ru.slice(1);
  zones.bottomLeft = bu.slice(0, 1);
  zones.bottomRight = bu.slice(1);
  for (const id of TOOL_IDS) {
    if (!seen.has(id)) zones[TOOLS[id].defaultZone].push(id);
  }

  const visible = {} as Record<ToolId, boolean>;
  for (const id of TOOL_IDS) {
    const v = (parsed.visible as Record<string, unknown> | undefined)?.[id];
    visible[id] = typeof v === "boolean" ? v : isDefaultVisible(id);
  }

  const es = parsed.edgeSize as Record<string, unknown> | undefined;
  const edgeSize = {
    left: finite(es?.left, EDGE_DEFAULTS.left),
    right: finite(es?.right, EDGE_DEFAULTS.right),
    bottom:
      typeof es?.bottom === "number" && Number.isFinite(es.bottom) && es.bottom > 0
        ? es.bottom
        : null,
  };

  const stackSize: Partial<Record<ToolId, number>> = {};
  const ss = parsed.stackSize as Record<string, unknown> | undefined;
  if (typeof ss === "object" && ss !== null) {
    for (const id of TOOL_IDS) {
      const n = ss[id];
      if (typeof n === "number" && Number.isFinite(n) && n > 0) stackSize[id] = n;
    }
  }
  return {
    v: 2,
    zones,
    visible,
    edgeSize,
    zoneSize: { left: null, right: null, bottom: null },
    stackSize,
    expandedPaths: [],
    respView: "body",
    reqView: "headers",
    reqCollapsed: false,
    respCollapsed: false,
    sectionSize: null,
    historySize: null,
  };
}

/**
 * Validate a payload. A tool listed on two zones is repaired by keeping
 * the first occurrence and re-homing the duplicate to its default zone.
 * Anything unusable falls back to defaults — silent, per store.ts policy.
 */
export function sanitize(parsed: unknown): LayoutPersist | null {
  if (typeof parsed !== "object" || parsed === null) return null;
  const p = parsed as Partial<LayoutPersist> & Record<string, unknown>;
  const v = p.v as unknown;
  if (v === 1) return sanitize(fromV1(p));
  if (v !== 2 || typeof p.zones !== "object" || p.zones === null) return null;

  const zones = {} as Record<ZoneId, ToolId[]>;
  for (const z of ZONES) zones[z] = [];
  const seen = new Set<ToolId>();
  // Pre-merge payloads listed `history` as its own tool (now merged into
  // `response`). `isToolId` filters it out, so record its presence while
  // scanning the raw zone lists for the zone migration below.
  let legacyHistoryPresent = false;
  for (const z of ZONES) {
    const list = p.zones[z] as unknown[] | undefined;
    if (!Array.isArray(list)) continue;
    for (const item of list) {
      if (item === "history") legacyHistoryPresent = true;
      if (!isToolId(item) || seen.has(item)) continue;
      seen.add(item);
      zones[z].push(item);
    }
  }
  // Pre-merge payloads listed `request` as its own tool; it was folded
  // into `response` (ExchangePanel), so its zone/stackSize entries are
  // dropped by the filters above. Remember its visibility for the
  // migration below — read from the raw payload, since `visible` is
  // rebuilt fresh from TOOL_IDS (which no longer has `request`).
  const rawVisible = p.visible as Record<string, unknown> | undefined;
  const legacyReqVisible = rawVisible?.request === true;
  const legacyHistVisible = rawVisible?.history === true;
  // (v1 never shipped, so fromV1's payload skips this OR — accepted.)
  // Tools absent from the payload (vanished, or introduced by an app
  // upgrade) return to their default zone.
  const introduced: ToolId[] = [];
  for (const id of TOOL_IDS) {
    if (!seen.has(id)) {
      zones[TOOLS[id].defaultZone].push(id);
      introduced.push(id);
    }
  }
  // Migration: the merged Exchange window now defaults to 下左. A payload
  // from before the merge had History in bottomLeft and Exchange in
  // bottomRight; once History is filtered out, bottomLeft is empty, so
  // move the standard bottom-right response there. User-customized zones
  // (right rails, rightTop, …) are left untouched, and we only relocate
  // into a fully empty zone.
  const respZone = ZONES.find((z) => zones[z].includes("response"));
  if (legacyHistoryPresent && respZone === "bottomRight" && zones.bottomLeft.length === 0) {
    zones.bottomRight = zones.bottomRight.filter((t) => t !== "response");
    zones.bottomLeft.push("response");
  }

  const visible = {} as Record<ToolId, boolean>;
  for (const id of TOOL_IDS) {
    visible[id] =
      typeof p.visible?.[id] === "boolean"
        ? p.visible[id]
        : isDefaultVisible(id);
  }
  // An introduced tool never steals its zone from a tool the payload
  // already shows there — it lands hidden until toggled (Alt+N / stripe).
  for (const id of introduced) {
    const zone = ZONES.find((z) => zones[z].includes(id));
    if (zone && zones[zone].some((t) => t !== id && visible[t])) visible[id] = false;
  }
  // Enforce one visible tool per zone on load (legacy payloads could show
  // several): keep the most recently placed — last in the zone's order,
  // matching moveTool — and hide the rest.
  for (const z of ZONES) {
    let kept = false;
    for (let i = zones[z].length - 1; i >= 0; i--) {
      const t = zones[z][i];
      if (!visible[t]) continue;
      if (kept) visible[t] = false;
      else kept = true;
    }
  }
  // Migration: a user who showed only the old `request` window must still
  // see the merged Exchange window. Runs after the one-per-zone
  // enforcement so the guarantee holds even when `response` lost the fight
  // in its zone; revealing it hides that zone's other visible tools —
  // same semantics as toggleTool. Idempotent, so no write-back needed.
  if (legacyReqVisible && !visible.response) {
    visible.response = true;
    const zone = ZONES.find((z) => zones[z].includes("response"));
    if (zone) for (const t of zones[zone]) if (t !== "response") visible[t] = false;
  }
  // Same migration for the old `history` tool: a user who showed only
  // History must still see the merged Exchange window (which now owns the
  // history list). Idempotent, like the request migration above.
  if (legacyHistVisible && !visible.response) {
    visible.response = true;
    const zone = ZONES.find((z) => zones[z].includes("response"));
    if (zone) for (const t of zones[zone]) if (t !== "response") visible[t] = false;
  }

  const es = p.edgeSize;
  const zs = p.zoneSize;
  const sz = (v: unknown): number | null =>
    typeof v === "number" && Number.isFinite(v) && v > 0 ? v : null;
  const edgeSize = {
    left: finite(es?.left, EDGE_DEFAULTS.left),
    right: finite(es?.right, EDGE_DEFAULTS.right),
    bottom: sz(es?.bottom),
  };
  const zoneSize = { left: sz(zs?.left), right: sz(zs?.right), bottom: sz(zs?.bottom) };

  const stackSize: Partial<Record<ToolId, number>> = {};
  if (typeof p.stackSize === "object" && p.stackSize !== null) {
    for (const id of TOOL_IDS) {
      const n = p.stackSize[id];
      if (typeof n === "number" && Number.isFinite(n) && n > 0) stackSize[id] = n;
    }
  }

  const reqView = oneOf(p.reqView, REQ_VIEWS, "headers");
  const respView = oneOf(p.respView, RESP_VIEWS, "body");
  const reqCollapsed = typeof p.reqCollapsed === "boolean" ? p.reqCollapsed : false;
  const respCollapsed = typeof p.respCollapsed === "boolean" ? p.respCollapsed : false;
  const sectionSize =
    typeof p.sectionSize === "number" && Number.isFinite(p.sectionSize) && p.sectionSize > 0
      ? Math.round(p.sectionSize)
      : null;
  const historySize =
    typeof p.historySize === "number" && Number.isFinite(p.historySize) && p.historySize > 0
      ? Math.round(p.historySize)
      : null;
  const expandedPaths = sanitizeExpandedPaths(p.expandedPaths);

  return {
    v: 2,
    zones,
    visible,
    edgeSize,
    zoneSize,
    stackSize,
    expandedPaths,
    respView,
    reqView,
    reqCollapsed,
    respCollapsed,
    sectionSize,
    historySize,
  };
}

function loadLayout(): LayoutPersist {
  try {
    const raw = localStorage.getItem(LS_LAYOUT);
    if (raw != null) {
      const clean = sanitize(JSON.parse(raw));
      if (clean) {
        for (const key of LEGACY_KEYS) localStorage.removeItem(key);
        return clean;
      }
    }
  } catch {
    /* corrupt layout keys are not worth surfacing (store.ts policy) */
  }
  const seeded = migrateLegacy(defaultLayout());
  try {
    localStorage.setItem(LS_LAYOUT, JSON.stringify(seeded));
  } catch {
    /* storage may be unavailable; session still works unpersisted */
  }
  return seeded;
}

/** Tools assigned to an edge (both zones), in top→bottom order. */
export function edgeTools(
  layout: Pick<LayoutPersist, "zones">,
  edge: EdgeId,
): ToolId[] {
  const [a, b] = EDGE_ZONES[edge];
  return [...layout.zones[a], ...layout.zones[b]];
}

/** Width/height an edge occupies: stripe, plus rails when shown. */
export function edgeTotal(
  layout: Pick<LayoutPersist, "zones" | "visible" | "edgeSize">,
  edge: EdgeId,
): number {
  const tools = edgeTools(layout, edge);
  if (tools.length === 0) return 0;
  const anyVisible = tools.some((id) => layout.visible[id]);
  if (!anyVisible) return STRIPE_W;
  if (edge === "bottom") return layout.edgeSize.bottom ?? BOTTOM_DEFAULT;
  return STRIPE_W + layout.edgeSize[edge];
}

/** Clamp edge sizes against the live window so the editor keeps its min. */
function reclampSizes(p: LayoutPersist): LayoutPersist {
  const vw = window.innerWidth;
  const vh = window.innerHeight;
  const out: LayoutPersist = {
    ...p,
    edgeSize: { ...p.edgeSize },
    zoneSize: { ...p.zoneSize },
  };
  const leftOn = edgeTools(out, "left").some((id) => out.visible[id]);
  const rightOn = edgeTools(out, "right").some((id) => out.visible[id]);
  const bottomOn = edgeTools(out, "bottom").some((id) => out.visible[id]);

  // Right first (reserving the unclamped left's claim), then left against
  // the settled right — mirrors readSplits() right-then-left priority.
  if (rightOn) {
    const max = vw - EDITOR_MIN - edgeTotal(out, "left") - STRIPE_W;
    out.edgeSize.right = clamp(out.edgeSize.right, 260, Math.max(260, max));
  }
  if (leftOn) {
    const max = vw - EDITOR_MIN - edgeTotal(out, "right") - STRIPE_W;
    out.edgeSize.left = clamp(out.edgeSize.left, 200, Math.max(200, max));
  }
  if (bottomOn) {
    const h = out.edgeSize.bottom ?? BOTTOM_DEFAULT;
    out.edgeSize.bottom = clamp(h, 140, Math.max(140, vh - 160));
    if (out.zoneSize.bottom != null) {
      out.zoneSize.bottom = clamp(
        out.zoneSize.bottom,
        160,
        Math.max(160, vw - 160),
      );
    }
  }
  if (out.zoneSize.left != null) {
    out.zoneSize.left = clamp(out.zoneSize.left, 100, Math.max(100, vh - 300));
  }
  if (out.zoneSize.right != null) {
    out.zoneSize.right = clamp(out.zoneSize.right, 100, Math.max(100, vh - 300));
  }
  return out;
}

export function persistOf(
  p: Pick<
    LayoutPersist,
    | "zones"
    | "visible"
    | "edgeSize"
    | "zoneSize"
    | "stackSize"
    | "respView"
    | "reqView"
    | "reqCollapsed"
    | "respCollapsed"
    | "sectionSize"
    | "historySize"
  >,
  treeExpanded: Set<string>,
): LayoutPersist {
  return {
    v: 2,
    zones: Object.fromEntries(ZONES.map((z) => [z, [...p.zones[z]]])) as Record<
      ZoneId,
      ToolId[]
    >,
    visible: { ...p.visible },
    edgeSize: { ...p.edgeSize },
    zoneSize: { ...p.zoneSize },
    stackSize: { ...p.stackSize },
    expandedPaths: [...treeExpanded].sort(),
    respView: p.respView,
    reqView: p.reqView,
    reqCollapsed: p.reqCollapsed,
    respCollapsed: p.respCollapsed,
    sectionSize: p.sectionSize,
    historySize: p.historySize,
  };
}

export const useLayout = create<LayoutState>((set, get) => {
  const write = () => {
    try {
      localStorage.setItem(LS_LAYOUT, JSON.stringify(persistOf(get(), get().treeExpanded)));
    } catch {
      /* ignore quota/private-mode failures */
    }
  };
  /** Apply a persistable change; immediate writes unless told otherwise. */
  const apply = (patch: Partial<LayoutPersist>, persist = true) => {
    set(patch as Partial<LayoutState>);
    if (persist) write();
  };

  const initial = reclampSizes(loadLayout());

  return {
    ...initial,
    treeExpanded: new Set(initial.expandedPaths ?? []),
    respView: initial.respView ?? "body",
    reqView: initial.reqView ?? "headers",
    reqCollapsed: initial.reqCollapsed ?? false,
    respCollapsed: initial.respCollapsed ?? false,
    sectionSize: initial.sectionSize ?? null,
    historySize: initial.historySize ?? null,
    drag: null,

    toggleTool: (id) => {
      const { zones, visible } = get();
      const next = { ...visible, [id]: !visible[id] };
      // A zone shows at most one tool: revealing this one hides its
      // zone-mates (hiding keeps the others untouched).
      if (next[id]) {
        const zone = ZONES.find((z) => zones[z].includes(id));
        if (zone) for (const t of zones[zone]) if (t !== id) next[t] = false;
      }
      apply({ visible: next });
    },

    moveTool: (id, zone) => {
      const { zones, visible, edgeSize, zoneSize, stackSize } = get();
      const next = {} as Record<ZoneId, ToolId[]>;
      for (const z of ZONES) next[z] = zones[z].filter((t) => t !== id);
      next[zone].push(id);

      const nextVisible = { ...visible, [id]: true };
      // Landing on a zone replaces whatever was showing there.
      for (const t of next[zone]) if (t !== id) nextVisible[t] = false;
      const nextStack = { ...stackSize };
      delete nextStack[id]; // fresh share on the new zone
      const nextZoneSize = { ...zoneSize };
      const nextEdgeSize = { ...edgeSize };
      const edge = ZONE_EDGE[zone];
      // First tool landing on the bottom edge seeds its height.
      if (edge === "bottom" && nextEdgeSize.bottom == null) {
        nextEdgeSize.bottom = BOTTOM_DEFAULT;
      }
      apply({
        zones: next,
        visible: nextVisible,
        stackSize: nextStack,
        zoneSize: nextZoneSize,
        edgeSize: nextEdgeSize,
      });
    },

    hideTool: (id) => {
      apply({ visible: { ...get().visible, [id]: false } });
    },

    setEdgeSize: (edge, size, persist = true) => {
      const { edgeSize } = get();
      if (edge === "bottom") apply({ edgeSize: { ...edgeSize, bottom: size } }, persist);
      else apply({ edgeSize: { ...edgeSize, [edge]: size } }, persist);
    },

    setZoneSize: (edge, size, persist = true) => {
      apply({ zoneSize: { ...get().zoneSize, [edge]: size } }, persist);
    },

    clearZoneSize: (edge) => {
      apply({ zoneSize: { ...get().zoneSize, [edge]: null } });
    },

    setStackSize: (id, size, persist = true) => {
      apply({ stackSize: { ...get().stackSize, [id]: size } }, persist);
    },

    clearStackSize: (id) => {
      const next = { ...get().stackSize };
      delete next[id];
      apply({ stackSize: next });
    },

    resetEdge: (edge) => {
      const { edgeSize, zoneSize, stackSize, zones } = get();
      const nextEdge = { ...edgeSize };
      const nextZone = { ...zoneSize };
      const nextStack = { ...stackSize };
      if (edge === "bottom") {
        nextEdge.bottom = BOTTOM_DEFAULT;
        nextZone.bottom = null;
      } else {
        nextEdge[edge] = EDGE_DEFAULTS[edge];
        nextZone[edge] = null;
      }
      // Clear explicit stack shares of every tool on this edge.
      for (const z of EDGE_ZONES[edge]) {
        for (const id of zones[z]) delete nextStack[id];
      }
      apply({ edgeSize: nextEdge, zoneSize: nextZone, stackSize: nextStack });
    },

    reclamp: () => {
      const next = reclampSizes(persistOf(get(), get().treeExpanded));
      set({ edgeSize: next.edgeSize, zoneSize: next.zoneSize });
      write();
    },

    persistLayout: write,

    expandRoots: (paths) => {
      const expanded = new Set(get().treeExpanded);
      let changed = false;
      for (const p of paths) {
        if (!expanded.has(p)) {
          expanded.add(p);
          changed = true;
        }
      }
      if (changed) {
        set({ treeExpanded: expanded });
        write();
      }
    },

    toggleTreeExpanded: (path) => {
      const expanded = new Set(get().treeExpanded);
      if (expanded.has(path)) expanded.delete(path);
      else expanded.add(path);
      set({ treeExpanded: expanded });
      write();
    },

    setRespView: (view) => apply({ respView: view }),
    setReqView: (view) => apply({ reqView: view }),

    // Accordion rule: never both collapsed — collapsing one while the
    // other is down expands the other.
    toggleSection: (which) => {
      const { reqCollapsed, respCollapsed } = get();
      if (which === "request") {
        const next = !reqCollapsed;
        apply({ reqCollapsed: next, respCollapsed: next ? false : respCollapsed });
      } else {
        const next = !respCollapsed;
        apply({ respCollapsed: next, reqCollapsed: next ? false : reqCollapsed });
      }
    },
    setSectionSize: (size, persist = true) =>
      apply({ sectionSize: Math.round(size) }, persist),
    clearSectionSize: () => apply({ sectionSize: null }),
    setHistorySize: (size, persist = true) =>
      apply({ historySize: Math.round(size) }, persist),
    clearHistorySize: () => apply({ historySize: null }),

    beginDrag: (id, x, y) => {
      const rects = dropZoneRects(get().edgeSize);
      set({ drag: { id, x, y, rects, zone: rects ? hitZone(rects, x, y) : null } });
    },
    updateDrag: (x, y) => {
      const drag = get().drag;
      if (!drag) return;
      const zone = drag.rects ? hitZone(drag.rects, x, y) : null;
      set({ drag: { ...drag, x, y, zone } });
    },
    endDrag: () => {
      const drag = get().drag;
      set({ drag: null });
      if (drag?.zone) get().moveTool(drag.id, drag.zone);
    },
    cancelDrag: () => set({ drag: null }),
  };
});

export interface ZoneRect {
  x: number;
  y: number;
  w: number;
  h: number;
}
export type DropRects = Record<ZoneId, ZoneRect>;

/**
 * Six drop-target rectangles (viewport coords) for a header/icon drag —
 * IDEA-style: disjoint blocks that tile each dock. Each edge is one block
 * split at the live divider (measured from the rendered .tool-zone pair
 * when both panes exist, else at the midpoint); the bottom strip spans the
 * full width and takes the corners, so left/right blocks stop above it.
 * A hidden dock still claims the space it would occupy (stripe + edgeSize,
 * bottom defaults to BOTTOM_DEFAULT), clamped so tiny windows stay sane.
 */
export function dropZoneRects(
  edgeSize: Pick<LayoutPersist, "edgeSize">["edgeSize"],
): DropRects | null {
  const body = document.querySelector(".app-body")?.getBoundingClientRect();
  if (!body) return null;

  const bottomH = Math.min(edgeSize.bottom ?? BOTTOM_DEFAULT, body.height / 2);
  const bottomY = body.bottom - bottomH;
  const sideH = bottomY - body.top;
  const leftW = Math.min(STRIPE_W + edgeSize.left, body.width / 2);
  const rightW = Math.min(STRIPE_W + edgeSize.right, body.width / 2);

  /** Divider position along the edge; falls back to an even split. */
  const splitOf = (edge: EdgeId): number => {
    const [first, second] = EDGE_ZONES[edge];
    const fEl = document.querySelector(`.tool-zone[data-zone="${first}"]`);
    const sEl = document.querySelector(`.tool-zone[data-zone="${second}"]`);
    if (fEl && sEl) {
      const r = sEl.getBoundingClientRect();
      const c = edge === "bottom" ? r.x : r.y;
      // Only trust the live divider while it lands inside this block
      // (the bottom strip may be a hypothetical dock not yet shown).
      const lo = edge === "bottom" ? body.left + 80 : body.top + 40;
      const hi = edge === "bottom" ? body.right - 80 : bottomY - 40;
      if (c > lo && c < hi) return c;
    }
    return edge === "bottom"
      ? body.left + body.width / 2
      : body.top + sideH / 2;
  };

  const ls = splitOf("left");
  const rs = splitOf("right");
  const bs = splitOf("bottom");
  return {
    leftTop: { x: body.left, y: body.top, w: leftW, h: ls - body.top },
    leftBottom: { x: body.left, y: ls, w: leftW, h: bottomY - ls },
    rightTop: { x: body.right - rightW, y: body.top, w: rightW, h: rs - body.top },
    rightBottom: { x: body.right - rightW, y: rs, w: rightW, h: bottomY - rs },
    bottomLeft: { x: body.left, y: bottomY, w: bs - body.left, h: bottomH },
    bottomRight: { x: bs, y: bottomY, w: body.right - bs, h: bottomH },
  };
}

/** Bottom strip owns the corners; then left, then right (old zoneAt order). */
function hitZone(rects: DropRects, x: number, y: number): ZoneId | null {
  const inside = (r: ZoneRect) =>
    x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h;
  for (const z of EDGE_ZONES.bottom) if (inside(rects[z])) return z;
  for (const z of EDGE_ZONES.left) if (inside(rects[z])) return z;
  for (const z of EDGE_ZONES.right) if (inside(rects[z])) return z;
  return null;
}
