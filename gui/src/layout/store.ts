import { create } from "zustand";

import { readStorage, removeStorage, writeStorageJson } from "../storage";
import {
  BOTTOM_DEFAULT,
  EDGE_DEFAULTS,
  EDGE_ZONES,
  ZONE_EDGE,
  ZONES,
  type LayoutPersist,
  type LayoutState,
  type ToolId,
  type ZoneId,
  defaultLayout,
  dropZoneRects,
  hitZone,
  persistOf,
  reclampSizes,
  sanitize,
} from "./model";

const LS_LAYOUT = "httpc.layout";
/** Pre-dock keys; folded into `httpc.layout` once, then removed. */
const LEGACY_KEYS = ["httpc.splitLeft", "httpc.splitRight", "httpc.splitBottom"] as const;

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
    const raw = readStorage(key);
    if (raw == null) continue;
    const n = Number(raw);
    if (Number.isFinite(n) && n > 0) {
      if (key === "httpc.splitLeft") out.edgeSize.left = n;
      else if (key === "httpc.splitRight") out.edgeSize.right = n;
      else out.zoneSize.left = n;
    }
    removeStorage(key);
  }
  return out;
}

function loadLayout(): LayoutPersist {
  const raw = readStorage(LS_LAYOUT);
  if (raw != null) {
    try {
      const clean = sanitize(JSON.parse(raw));
      if (clean) {
        for (const key of LEGACY_KEYS) removeStorage(key);
        return clean;
      }
    } catch {
      /* corrupt layout keys are not worth surfacing (store.ts policy) */
    }
  }
  const seeded = migrateLegacy(defaultLayout());
  writeStorageJson(LS_LAYOUT, seeded);
  return seeded;
}

/** Coalesce writes during drags/resizes; flushes on drag end, window hide. */
const WRITE_DELAY_MS = 50;

export const useLayout = create<LayoutState>((set, get) => {
  let writeTimer: ReturnType<typeof setTimeout> | null = null;

  const write = (): void => {
    writeStorageJson(LS_LAYOUT, persistOf(get(), get().treeExpanded));
  };
  const flush = (): void => {
    if (writeTimer !== null) {
      clearTimeout(writeTimer);
      writeTimer = null;
    }
    write();
  };
  const scheduleWrite = (): void => {
    if (writeTimer !== null) return;
    writeTimer = setTimeout(() => {
      writeTimer = null;
      write();
    }, WRITE_DELAY_MS);
  };

  /** Apply a persistable change; coalesced writes unless told otherwise. */
  const apply = (patch: Partial<LayoutPersist>, persist = true) => {
    set(patch as Partial<LayoutState>);
    if (persist) scheduleWrite();
  };

  const initial = reclampSizes(loadLayout());

  return {
    ...initial,
    treeExpanded: new Set(initial.expandedPaths),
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
      scheduleWrite();
    },

    persistLayout: flush,

    expandPaths: (paths) => {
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
        scheduleWrite();
      }
    },

    toggleTreeExpanded: (path) => {
      const expanded = new Set(get().treeExpanded);
      if (expanded.has(path)) expanded.delete(path);
      else expanded.add(path);
      set({ treeExpanded: expanded });
      scheduleWrite();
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
    setSectionSize: (size, persist = true) => apply({ sectionSize: Math.round(size) }, persist),
    clearSectionSize: () => apply({ sectionSize: null }),
    setHistorySize: (size, persist = true) => apply({ historySize: Math.round(size) }, persist),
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
      // The move only scheduled a write; the drag ending is the moment a
      // user can lose state (window closed right after), so commit now.
      flush();
    },
    cancelDrag: () => set({ drag: null }),
  };
});

/** Flush any coalesced write; safe on unload and when nothing is pending. */
export function flushLayout(): void {
  useLayout.getState().persistLayout();
}

// Persist pending layout changes before the window goes away. Guarded for
// non-DOM test environments (layout.test.ts stubs a minimal window).
if (typeof window !== "undefined" && typeof window.addEventListener === "function") {
  window.addEventListener("beforeunload", flushLayout);
  if (typeof document !== "undefined" && typeof document.addEventListener === "function") {
    document.addEventListener("visibilitychange", () => {
      if (document.visibilityState === "hidden") flushLayout();
    });
  }
}
