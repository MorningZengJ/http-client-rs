import type { PointerEvent as ReactPointerEvent } from "react";
import {
  BOTTOM_DEFAULT,
  EDITOR_MIN,
  EDGE_ZONES,
  EXCHANGE_MIN_W,
  HISTORY_DEFAULT_W,
  HISTORY_MIN_W,
  SPLITTER_W,
  STRIPE_W,
  ZONE_EDGE,
  clamp,
  edgeTotal,
  useLayout,
  type EdgeId,
  type ToolId,
  type ZoneId,
} from "./layout";

type EdgeKind = "left" | "right" | "bottom";

interface ZoneSplitTarget {
  kind: "zone";
  /** Edge whose two zones are being re-proportioned. */
  edge: EdgeId;
}

interface StackTarget {
  kind: "stack";
  /** Tool whose share is being dragged (the lower/right window). */
  tool: ToolId;
  /** Zone the stack belongs to — decides axis. */
  zone: ZoneId;
}

type ResizeSpec = EdgeKind | ZoneSplitTarget | StackTarget | "section" | "history";

/** Min size of the lower/right share on a stacked edge. */
const MIN_SECONDARY = 100;
/** Space reserved for the upper/left pane on a stacked edge. */
const RESERVE_SECONDARY = 140;
/** Min size of the second zone / tool on the bottom edge. */
const MIN_PRIMARY = 160;
/** Min Request/Response section height in the Exchange window. */
const MIN_SECTION = 72;
/** Space reserved for the Response section below the splitter. */
const RESERVE_SECTION = 72;
const MIN_BOTTOM_EDGE = 140;
const RESERVE_BOTTOM_EDGE = 160;
const MIN_LEFT_EDGE = 200;
const MIN_RIGHT_EDGE = 260;

interface PointerDragOptions {
  event: ReactPointerEvent<HTMLElement>;
  /** Cursor lock applied to `<body>` while the drag runs. */
  mode: "splitting-col" | "splitting-row";
  onMove: (event: PointerEvent) => void;
  onFinish?: () => void;
}

/**
 * Shared pointer-capture lifecycle for the resize handles: capture on
 * the handle, listen for move/up/cancel, and always release the cursor
 * lock and run the caller's finish hook.
 */
function beginPointerDrag({ event, mode, onMove, onFinish }: PointerDragOptions): void {
  const handle = event.currentTarget;
  handle.setPointerCapture(event.pointerId);
  const finish = () => {
    handle.removeEventListener("pointermove", onMove);
    handle.removeEventListener("pointerup", finish);
    handle.removeEventListener("pointercancel", finish);
    onFinish?.();
  };
  handle.addEventListener("pointermove", onMove);
  handle.addEventListener("pointerup", finish);
  handle.addEventListener("pointercancel", finish);
  document.body.classList.add("splitting", mode);
}

/**
 * Resize drag for every split handle: edge widths/heights, the zone
 * splitter inside an edge, stack splitters inside a zone, the section
 * splitter inside the merged Exchange window, and the History|Exchange
 * horizontal splitter. All follow the original pointer-capture pattern
 * from App.tsx — startValue-anchored deltas, clamps negotiated against
 * live layout, body.splitting cursor lock, persist-on-release only when
 * actually moved.
 */
export function startResize(spec: ResizeSpec, event: ReactPointerEvent<HTMLDivElement>) {
  if (event.button !== 0) return;
  event.preventDefault();
  const handle = event.currentTarget;

  const layout = () => useLayout.getState();
  const body = document.querySelector(".app-body");
  if (!body) return;
  const bodyRect = body.getBoundingClientRect();
  const x0 = event.clientX;
  const y0 = event.clientY;

  let latest = 0;
  let moved = false;

  const releaseBody = () =>
    document.body.classList.remove("splitting", "splitting-col", "splitting-row");
  const finishCommon = () => {
    releaseBody();
    // Every splitter persists on release when actually moved; the section
    // splitter is the same (it now lives in httpc.layout).
    if (moved) layout().persistLayout();
  };

  if (typeof spec === "object" && spec.kind === "zone") {
    // ---- zone splitter: re-proportion the edge's two zones ----
    const { edge } = spec;
    const horizontal = edge === "bottom";
    const stackEl = handle.parentElement;
    if (!stackEl) return;
    const containerRect = stackEl.getBoundingClientRect();
    // Anchor on the second zone's live size at pointer-down.
    const secondZone = EDGE_ZONES[edge][1];
    const targetEl = stackEl.querySelector<HTMLElement>(`.tool-zone[data-zone="${secondZone}"]`);
    const measured = targetEl?.getBoundingClientRect();
    const anchor = measured
      ? horizontal
        ? measured.width
        : measured.height
      : horizontal
        ? containerRect.width / 2
        : containerRect.height / 2;
    latest = anchor;

    const onMove = (ev: PointerEvent) => {
      moved = true;
      // The second zone sits after the splitter (below/right); its size
      // follows the cursor: delta is negated on both axes.
      const delta = -(horizontal ? ev.clientX - x0 : ev.clientY - y0);
      const min = horizontal ? MIN_PRIMARY : MIN_SECONDARY;
      const max = horizontal
        ? containerRect.width - MIN_PRIMARY
        : containerRect.height - RESERVE_SECONDARY;
      latest = clamp(anchor + delta, min, Math.max(min, max));
      layout().setZoneSize(edge, Math.round(latest), false);
    };
    beginPointerDrag({
      event,
      mode: horizontal ? "splitting-col" : "splitting-row",
      onMove,
      onFinish: finishCommon,
    });
    return;
  }

  if (typeof spec === "object") {
    // ---- stack splitter: resize the lower/right tool's share ----
    const { tool, zone } = spec;
    const horizontal = ZONE_EDGE[zone] === "bottom";
    const stackEl = handle.parentElement;
    if (!stackEl) return;
    const containerRect = stackEl.getBoundingClientRect();
    const targetEl = stackEl.querySelector<HTMLElement>(`.tool-window[data-tool="${tool}"]`);
    const measured = targetEl?.getBoundingClientRect();
    const anchor = measured
      ? horizontal
        ? measured.width
        : measured.height
      : horizontal
        ? containerRect.width / 2
        : containerRect.height / 2;
    latest = anchor;

    const onMove = (ev: PointerEvent) => {
      moved = true;
      // Same convention as the zone splitter: the second tool sits after
      // the splitter, so negate the delta on both axes.
      const delta = -(horizontal ? ev.clientX - x0 : ev.clientY - y0);
      const min = horizontal ? MIN_PRIMARY : MIN_SECONDARY;
      const max = horizontal
        ? containerRect.width - MIN_PRIMARY
        : containerRect.height - RESERVE_SECONDARY;
      latest = clamp(anchor + delta, min, Math.max(min, max));
      layout().setStackSize(tool, Math.round(latest), false);
    };
    beginPointerDrag({
      event,
      mode: horizontal ? "splitting-col" : "splitting-row",
      onMove,
      onFinish: finishCommon,
    });
    return;
  }

  if (spec === "section") {
    // ---- ExchangePanel section splitter: Request section height ----
    // Must run before the `spec === "bottom"` check below, otherwise the
    // string falls through to the EdgeId branch.
    const container = handle.parentElement;
    if (!container) return;
    const containerRect = container.getBoundingClientRect();
    // Anchor on the Request section's live height at pointer-down (it
    // sits ABOVE the splitter, so the delta is NOT negated).
    const targetEl = container.querySelector<HTMLElement>('.exchange-sec[data-sec="request"]');
    const measured = targetEl?.getBoundingClientRect();
    const anchor = measured ? measured.height : containerRect.height / 2;
    latest = anchor;

    const onMove = (ev: PointerEvent) => {
      moved = true;
      // 72 ≈ section header + a sliver of content; the ceiling leaves
      // room for the Response header and the splitter itself.
      const max = Math.max(MIN_SECTION, containerRect.height - RESERVE_SECTION);
      latest = clamp(anchor + (ev.clientY - y0), MIN_SECTION, max);
      layout().setSectionSize(latest, false);
    };
    beginPointerDrag({ event, mode: "splitting-row", onMove, onFinish: finishCommon });
    return;
  }

  if (spec === "history") {
    // ---- merged Exchange window: History pane width ----
    // Must run before the `spec === "bottom"` check below, otherwise the
    // string falls through to the EdgeId branch.
    const container = handle.parentElement;
    if (!container) return;
    const containerRect = container.getBoundingClientRect();
    // Anchor on the History pane's live width at pointer-down. It sits
    // LEFT of the splitter, so the delta is NOT negated.
    const targetEl = container.querySelector<HTMLElement>(".exchange-hist");
    const measured = targetEl?.getBoundingClientRect();
    const anchor = measured ? measured.width : HISTORY_DEFAULT_W;
    latest = anchor;

    const onMove = (ev: PointerEvent) => {
      moved = true;
      // Always reserve EXCHANGE_MIN_W + the splitter for the right pane;
      // in a dock narrower than that the History pane is pinned to the
      // remaining (possibly zero) width instead of overflowing — the
      // component's inline max-width uses the same budget.
      const max = Math.max(0, containerRect.width - SPLITTER_W - EXCHANGE_MIN_W);
      const min = Math.min(HISTORY_MIN_W, max);
      latest = clamp(anchor + (ev.clientX - x0), min, max);
      layout().setHistorySize(latest, false);
    };
    beginPointerDrag({ event, mode: "splitting-col", onMove, onFinish: finishCommon });
    return;
  }

  if (spec === "bottom") {
    // ---- main row | bottom edge: height ----
    const startValue = layout().edgeSize.bottom ?? BOTTOM_DEFAULT;
    latest = startValue;
    const onMove = (ev: PointerEvent) => {
      moved = true;
      // The bottom edge is anchored to the container's bottom, so moving
      // the splitter down (cursor down) must shrink it.
      latest = clamp(
        startValue - (ev.clientY - y0),
        MIN_BOTTOM_EDGE,
        Math.max(MIN_BOTTOM_EDGE, bodyRect.height - RESERVE_BOTTOM_EDGE),
      );
      layout().setEdgeSize("bottom", Math.round(latest), false);
    };
    beginPointerDrag({ event, mode: "splitting-row", onMove, onFinish: finishCommon });
    return;
  }

  // ---- left / right edge: width, editor keeps >= EDITOR_MIN ----
  const edge = spec;
  const startValue = layout().edgeSize[edge];
  latest = startValue;
  const onMove = (ev: PointerEvent) => {
    moved = true;
    const st = layout();
    const dx = ev.clientX - x0;
    if (edge === "left") {
      const max = bodyRect.width - edgeTotal(st, "right") - EDITOR_MIN - STRIPE_W;
      latest = clamp(startValue + dx, MIN_LEFT_EDGE, Math.max(MIN_LEFT_EDGE, max));
      st.setEdgeSize("left", Math.round(latest), false);
    } else {
      const max = bodyRect.width - edgeTotal(st, "left") - EDITOR_MIN - STRIPE_W;
      latest = clamp(startValue - dx, MIN_RIGHT_EDGE, Math.max(MIN_RIGHT_EDGE, max));
      st.setEdgeSize("right", Math.round(latest), false);
    }
  };
  beginPointerDrag({ event, mode: "splitting-col", onMove, onFinish: finishCommon });
}

/**
 * Drag a tool by its window header or by its icon on a tool stripe.
 * 4px threshold, then a ghost chip follows the cursor and the six dock
 * blocks highlight; release on a block re-docks (same zone = reorder to
 * end), release in the editor cancels. Escape cancels at any point.
 * A real drag suppresses the click that would otherwise follow pointerup
 * (so a stripe icon drag never toggles visibility).
 */
export function startToolMove(id: ToolId, event: ReactPointerEvent<HTMLElement>) {
  if (event.button !== 0) return;
  // Buttons *inside* a header (⋮ menu) never start a move; the stripe's
  // own button is the drag source itself and is allowed.
  const btn = (event.target as HTMLElement).closest("button");
  if (btn && btn !== event.currentTarget) return;
  // Keep native mousedown defaults (focus) on buttons so the paired click
  // still fires; headers preventDefault to block text selection.
  if (!(event.currentTarget instanceof HTMLButtonElement)) event.preventDefault();
  const handle = event.currentTarget;
  handle.setPointerCapture(event.pointerId);

  const x0 = event.clientX;
  const y0 = event.clientY;
  let started = false;

  const cleanup = () => {
    handle.removeEventListener("pointermove", onMove);
    handle.removeEventListener("pointerup", finish);
    handle.removeEventListener("pointercancel", cancel);
    window.removeEventListener("keydown", onKey, true);
  };
  const markDragEnd = () => {
    document.body.classList.remove("moving-tool");
    suppressClick = true;
    // The synthetic click (if any) is dispatched right after pointerup,
    // before this timer; the flag never outlives the current task pair.
    window.setTimeout(() => {
      suppressClick = false;
    }, 0);
  };
  const finish = () => {
    cleanup();
    if (started) {
      markDragEnd();
      useLayout.getState().endDrag();
    }
  };
  const cancel = () => {
    cleanup();
    if (started) {
      markDragEnd();
      useLayout.getState().cancelDrag();
    }
  };
  const onKey = (ev: KeyboardEvent) => {
    if (ev.key === "Escape") {
      ev.preventDefault();
      cancel();
    }
  };
  const onMove = (ev: PointerEvent) => {
    if (!started) {
      if (Math.hypot(ev.clientX - x0, ev.clientY - y0) < 4) return;
      started = true;
      document.body.classList.add("moving-tool");
      useLayout.getState().beginDrag(id, ev.clientX, ev.clientY);
    }
    useLayout.getState().updateDrag(ev.clientX, ev.clientY);
  };

  handle.addEventListener("pointermove", onMove);
  handle.addEventListener("pointerup", finish);
  handle.addEventListener("pointercancel", cancel);
  window.addEventListener("keydown", onKey, true);
}

/** Set when a real drag ends; read (and cleared) by the stripe's onClick. */
let suppressClick = false;

/**
 * Consume the "a drag just ended" flag. Exactly one call may observe it
 * (the click paired with the drag); afterwards it reports false until the
 * next drag, and an idle timer guarantees it can never get stuck.
 */
export function consumeDragSuppress(): boolean {
  const v = suppressClick;
  suppressClick = false;
  return v;
}
