import type { PointerEvent as ReactPointerEvent } from "react";
import { useEditorLayout, zoneFromRatios } from "./editorLayout";
import type { LayoutPreview, TabDragState } from "./editorLayout";

/**
 * Drag a tab to reorder it in its strip, move it into another window,
 * or split a window by dropping the tab on one of its four edges
 * (IDEA's Editor Split). Follows the dock-drag pattern in layoutDrag.ts:
 * 4px threshold, pointer capture on the tab element, Escape cancels,
 * and a real drag suppresses the click that would otherwise follow.
 *
 * Hit testing uses `document.elementFromPoint` (the floating ghost is
 * pointer-events: none, so it never blocks the lookup):
 *  - over a tab strip   → reorder (same strip) or move (other strip)
 *  - over an editor area → 20% edge bands pick left/right/top/bottom,
 *    the middle 60% moves the tab into that window
 *  - anywhere else      → no preview; release cancels
 *
 * The two decision functions are pure and exported so the hit-test and
 * drop-dispatch logic is covered by tests without a DOM environment.
 */

const THRESHOLD = 4;

/** Minimal structural surface the hit test needs (real DOM elements
 *  satisfy it; tests can use a fake chain of elements). */
export interface HitElement {
  closest(selector: string): HitElement | null;
  dataset: Record<string, string | undefined>;
  getBoundingClientRect(): {
    left: number;
    top: number;
    width: number;
    height: number;
  };
}

export interface PointerHit {
  /** Topmost element under the pointer, or null outside the window. */
  el: HitElement | null;
  x: number;
  y: number;
}

/**
 * Compute the drop preview for a pointer hit over the editor surface.
 * Pure: the only DOM-dependent input is the hit element itself.
 */
export function resolvePreview(
  hit: PointerHit,
  leafId: string,
  path: string,
): LayoutPreview | null {
  const { el, x, y } = hit;
  if (!el) return null;
  // 1. A tab strip: same strip reorders, another strip accepts the tab.
  const strip = el.closest("[data-leaf-strip]");
  if (strip) {
    const stripLeafId = strip.dataset.leafStrip;
    if (!stripLeafId) return null;
    if (stripLeafId === leafId) {
      const tabEl = el.closest("[data-tab-path]");
      const targetPath = tabEl?.dataset.tabPath;
      if (targetPath && targetPath !== path) {
        const rect = tabEl.getBoundingClientRect();
        return {
          kind: "reorder",
          leafId,
          targetPath,
          before: x < rect.left + rect.width / 2,
        };
      }
      return null;
    }
    return { kind: "split", leafId: stripLeafId, zone: "move" };
  }
  // 2. An editor area: the 20% edge bands decide the split direction.
  const area = el.closest("[data-leaf-editor]");
  if (area) {
    const areaLeafId = area.dataset.leafEditor;
    if (!areaLeafId) return null;
    const rect = area.getBoundingClientRect();
    return {
      kind: "split",
      leafId: areaLeafId,
      zone: zoneFromRatios(
        (x - rect.left) / Math.max(1, rect.width),
        (y - rect.top) / Math.max(1, rect.height),
      ),
    };
  }
  return null;
}

/**
 * Apply a finished drag: dispatch the store action the preview calls
 * for. A null preview (dropped outside every window) cancels.
 */
export function applyDrop(
  drag: TabDragState,
  preview: LayoutPreview | null,
): void {
  if (!preview) return;
  const state = useEditorLayout.getState();
  if (preview.kind === "reorder" && preview.leafId === drag.fromLeafId) {
    state.reorderTab(
      drag.fromLeafId,
      drag.path,
      preview.targetPath,
      preview.before,
    );
  } else if (preview.kind === "split") {
    if (preview.zone === "move") {
      state.moveTab(drag.fromLeafId, drag.path, preview.leafId);
    } else {
      state.splitLeaf(preview.leafId, preview.zone, drag.path);
    }
  }
}

/** Set when a real drag ends; read (and cleared) by the tab's onClick. */
let suppressClick = false;

/**
 * Consume the "a tab drag just ended" flag. Exactly one call may observe
 * it (the click paired with the drag); afterwards it reports false until
 * the next drag, and a timer guarantees it can never get stuck.
 */
export function consumeTabDragSuppress(): boolean {
  const v = suppressClick;
  suppressClick = false;
  return v;
}

export function startTabDrag(
  leafId: string,
  path: string,
  event: ReactPointerEvent<HTMLElement>,
) {
  if (event.button !== 0) return;
  // Buttons inside the tab (close, …) never start a drag.
  const btn = (event.target as HTMLElement).closest("button");
  if (btn) return;
  event.preventDefault();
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
    document.body.classList.remove("tab-dragging");
    suppressClick = true;
    window.setTimeout(() => {
      suppressClick = false;
    }, 0);
  };
  const finish = () => {
    cleanup();
    if (!started) {
      useEditorLayout.getState().setDrag(null);
      return;
    }
    markDragEnd();
    const state = useEditorLayout.getState();
    const { drag, preview } = state;
    state.setDrag(null);
    state.setPreview(null);
    if (drag) applyDrop(drag, preview);
  };
  const cancel = () => {
    cleanup();
    if (started) {
      markDragEnd();
      useEditorLayout.getState().setDrag(null);
      useEditorLayout.getState().setPreview(null);
    }
  };
  const onKey = (ev: KeyboardEvent) => {
    if (ev.key === "Escape") {
      ev.preventDefault();
      cancel();
    }
  };

  const updatePreview = (x: number, y: number) => {
    useEditorLayout
      .getState()
      .setPreview(
        resolvePreview(
          {
            el: document.elementFromPoint(x, y) as HitElement | null,
            x,
            y,
          },
          leafId,
          path,
        ),
      );
  };

  const onMove = (ev: PointerEvent) => {
    const state = useEditorLayout.getState();
    if (!started) {
      if (Math.hypot(ev.clientX - x0, ev.clientY - y0) < THRESHOLD) return;
      started = true;
      document.body.classList.add("tab-dragging");
    }
    state.setDrag({ fromLeafId: leafId, path, x: ev.clientX, y: ev.clientY });
    updatePreview(ev.clientX, ev.clientY);
  };

  handle.addEventListener("pointermove", onMove);
  handle.addEventListener("pointerup", finish);
  handle.addEventListener("pointercancel", cancel);
  window.addEventListener("keydown", onKey, true);
}
