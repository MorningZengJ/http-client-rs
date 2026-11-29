import { create } from "zustand";
import type { PointerEvent as ReactPointerEvent } from "react";

/** Same clamp contract as layout.ts; kept local so this module does not
 *  pull in the dock layout's localStorage/window initialization. */
const clamp = (v: number, min: number, max: number) =>
  Math.min(Math.max(v, min), Math.max(min, max));

/**
 * IDEA-style editor split tree: the editor area is a recursively nested
 * binary split (like VS Code's GridView / JetBrains' SplitPane). A
 * `split` node divides its two children along `direction`; a `leaf` is
 * one editor window with its own tab strip, tabs and active tab.
 *
 * File instances (buffers, run state, Monaco models) stay in the app
 * store's global `tabs` registry; leaves only own *paths*. Moving a tab
 * between leaves therefore moves the reference, never the file — the
 * Monaco model for a path is shared by every editor that shows it, so
 * edits, cursor and undo history survive the move.
 */

export type SplitDirection = "horizontal" | "vertical";

export interface EditorLeaf {
  type: "leaf";
  id: string;
  /** Open file paths owned by this leaf, in display order. */
  tabs: string[];
  /** Path of the visible tab; `null` when the leaf holds no tabs. */
  activeTabId: string | null;
}

export interface EditorSplit {
  type: "split";
  id: string;
  /** `horizontal` = side by side, `vertical` = stacked. */
  direction: SplitDirection;
  /** Share of the first child (0..1); the second child gets 1 - ratio. */
  ratio: number;
  children: [EditorNode, EditorNode];
}

export type EditorNode = EditorLeaf | EditorSplit;

/** The primary window: home of the Settings surface, never auto-removed. */
export const MAIN_LEAF_ID = "main";

/** Smallest size (px) any editor pane keeps while a splitter is dragged. */
export const EDITOR_SPLIT_MIN = 180;

const LS_EDITOR_LAYOUT = "httpc.editorLayout";

let leafSeq = 0;
let splitSeq = 0;
const makeLeafId = () => `leaf-${++leafSeq}`;
const makeSplitId = () => `split-${++splitSeq}`;

/* ---- pure tree helpers (exported for tests) ---- */

/** Find a leaf by id anywhere in the tree. */
export function findLeaf(node: EditorNode, id: string): EditorLeaf | null {
  if (node.type === "leaf") return node.id === id ? node : null;
  return (
    findLeaf(node.children[0], id) ?? findLeaf(node.children[1], id)
  );
}

/** Find the leaf that owns `path`, or null when no leaf shows it. */
export function findLeafByPath(
  node: EditorNode,
  path: string,
): EditorLeaf | null {
  if (node.type === "leaf") return node.tabs.includes(path) ? node : null;
  return (
    findLeafByPath(node.children[0], path) ??
    findLeafByPath(node.children[1], path)
  );
}

/** Find the sibling node of `id` (the other child of its parent split). */
export function findSiblingNode(
  node: EditorNode,
  id: string,
): EditorNode | null {
  if (node.type === "leaf") return null;
  for (const child of node.children) {
    if (child.type === "leaf" && child.id === id) {
      return node.children[0] === child ? node.children[1] : node.children[0];
    }
  }
  return (
    findSiblingNode(node.children[0], id) ?? findSiblingNode(node.children[1], id)
  );
}

/** The first leaf in traversal order (used to absorb migrated tabs). */
export function firstLeaf(node: EditorNode): EditorLeaf {
  if (node.type === "leaf") return node;
  return firstLeaf(node.children[0]);
}

/** Map over the leaf with `id`, rebuilding the tree immutably. The
 *  callback may return a whole subtree (e.g. a fresh split replacing the
 *  leaf). */
export function updateLeaf(
  node: EditorNode,
  id: string,
  update: (leaf: EditorLeaf) => EditorNode,
): EditorNode {
  if (node.type === "leaf") return node.id === id ? update(node) : node;
  return {
    ...node,
    children: [
      updateLeaf(node.children[0], id, update),
      updateLeaf(node.children[1], id, update),
    ],
  };
}

/**
 * Remove the leaf with `id` and collapse its parent split to the
 * sibling. Returns null only when the whole tree disappears (cannot
 * happen in practice: the last window is never removable).
 */
export function removeLeafFromTree(
  node: EditorNode,
  id: string,
): EditorNode | null {
  if (node.type === "leaf") return node.id === id ? null : node;
  const nextA = removeLeafFromTree(node.children[0], id);
  const nextB = removeLeafFromTree(node.children[1], id);
  if (nextA === null) return nextB;
  if (nextB === null) return nextA;
  return { ...node, children: [nextA, nextB] };
}

/** Every leaf id in the tree, in traversal order. */
export function collectLeafIds(node: EditorNode): string[] {
  if (node.type === "leaf") return [node.id];
  return [
    ...collectLeafIds(node.children[0]),
    ...collectLeafIds(node.children[1]),
  ];
}

/* ---- drag / preview state ---- */

export interface TabDragState {
  fromLeafId: string;
  path: string;
  x: number;
  y: number;
}

export type SplitZone = "left" | "right" | "top" | "bottom" | "move";

/** Editor-area drop preview: which pane and which split zone. */
export interface SplitPreview {
  kind: "split";
  leafId: string;
  zone: SplitZone;
}

/** Tab-strip drop preview: reorder the dragged tab around `targetPath`. */
export interface ReorderPreview {
  kind: "reorder";
  leafId: string;
  targetPath: string;
  /** Insert before the target tab (left/top half) or after it. */
  before: boolean;
}

export type LayoutPreview = SplitPreview | ReorderPreview;

/** `left`/`right` split the pane horizontally, `top`/`bottom` vertically. */
export function zoneToDirection(zone: SplitZone): SplitDirection {
  return zone === "top" || zone === "bottom" ? "vertical" : "horizontal";
}

/** Drop-zone edge band: the outer 20% of a pane decides the split edge. */
export const EDGE_BAND = 0.2;

/**
 * The 20% edge bands of the spec: which split zone a pointer position
 * (relative fractions of the editor area) falls into. The middle 60%
 * means "move the tab into this window". Corners prefer the horizontal
 * band (left/right are checked first).
 */
export function zoneFromRatios(rx: number, ry: number): SplitZone {
  if (rx < EDGE_BAND) return "left";
  if (rx > 1 - EDGE_BAND) return "right";
  if (ry < EDGE_BAND) return "top";
  if (ry > 1 - EDGE_BAND) return "bottom";
  return "move";
}

/** Serialized form (persisted); ratios survive a restart. */
interface EditorLayoutPersist {
  v: 1;
  root: EditorNode;
  activeLeafId: string;
}

/** Shape-check one node of a parsed payload. */
function isValidNode(node: unknown): node is EditorNode {
  if (!node || typeof node !== "object") return false;
  const n = node as Record<string, unknown>;
  if (n.type === "leaf") {
    return (
      typeof n.id === "string" &&
      Array.isArray(n.tabs) &&
      n.tabs.every((t) => typeof t === "string") &&
      (n.activeTabId === null || typeof n.activeTabId === "string")
    );
  }
  if (n.type === "split") {
    return (
      typeof n.id === "string" &&
      (n.direction === "horizontal" || n.direction === "vertical") &&
      typeof n.ratio === "number" &&
      Number.isFinite(n.ratio) &&
      Array.isArray(n.children) &&
      n.children.length === 2 &&
      isValidNode(n.children[0]) &&
      isValidNode(n.children[1])
    );
  }
  return false;
}

/** Shape-check a parsed payload; anything malformed yields null. */
function parseLayout(raw: string): EditorLayoutPersist | null {
  try {
    const parsed: unknown = JSON.parse(raw);
    if (
      !parsed ||
      typeof parsed !== "object" ||
      (parsed as EditorLayoutPersist).v !== 1
    ) {
      return null;
    }
    const p = parsed as EditorLayoutPersist;
    if (!isValidNode(p.root)) return null;
    return p;
  } catch {
    return null;
  }
}

/**
 * Advance the id counters past the restored tree so ids generated this
 * session can never collide with persisted ones (the counters reset on
 * every app start).
 */
function bumpSequences(node: EditorNode): void {
  if (node.type === "leaf") {
    const match = /^leaf-(\d+)$/.exec(node.id);
    if (match) leafSeq = Math.max(leafSeq, Number(match[1]));
    return;
  }
  const match = /^split-(\d+)$/.exec(node.id);
  if (match) splitSeq = Math.max(splitSeq, Number(match[1]));
  bumpSequences(node.children[0]);
  bumpSequences(node.children[1]);
}

function defaultRoot(): EditorNode {
  return {
    type: "leaf",
    id: MAIN_LEAF_ID,
    tabs: [],
    activeTabId: null,
  };
}

interface EditorLayoutState {
  layout: EditorNode;
  /** Focused window; the global `activePath` follows its active tab. */
  activeLeafId: string;
  drag: TabDragState | null;
  preview: LayoutPreview | null;

  setActiveLeaf: (id: string) => void;
  /** Activate `path` inside `leafId` and focus that window. */
  activateTab: (leafId: string, path: string) => void;
  /** Focus the window that owns `path` and activate the tab there
   *  (used when a file is opened from the workspace tree). */
  focusTab: (path: string) => void;
  /**
   * Split `leafId` along the named zone; `tabPath` (typically the
   * leaf's active tab) moves into the new pane. The new pane lands on
   * the side/edge the zone names (left/right/top/bottom).
   */
  splitLeaf: (
    leafId: string,
    zone: SplitZone,
    tabPath: string | null,
  ) => void;
  /** Move a tab from one window to another (optionally at `index`). */
  moveTab: (
    fromLeafId: string,
    path: string,
    toLeafId: string,
    index?: number,
  ) => void;
  /** Reorder a tab within its own strip around `targetPath`. */
  reorderTab: (
    leafId: string,
    path: string,
    targetPath: string,
    before: boolean,
  ) => void;
  /**
   * Close a split window: its tabs migrate to the adjacent window and
   * the split collapses. Refused for the last window and for the main
   * leaf (which owns the Settings surface).
   */
  removeLeaf: (leafId: string) => void;
  /** Update a split's ratio (first child's share). */
  setRatio: (splitId: string, ratio: number, persist?: boolean) => void;
  /** A file was opened: it belongs to the focused window. */
  registerTab: (path: string) => void;
  /** A file was closed: drop it from every window, clean up empties. */
  unregisterTab: (path: string) => void;
  /** Fill a pristine layout (mock seed / first-run fallback). */
  seedTabs: (paths: string[], activePath: string | null) => void;
  /** Apply the persisted tree, sanitized against the open tabs. */
  restore: (knownPaths: Set<string>) => void;
  setDrag: (drag: TabDragState | null) => void;
  setPreview: (preview: LayoutPreview | null) => void;
  persist: () => void;
}

function sanitize(
  node: EditorNode,
  knownPaths: Set<string>,
): EditorNode | null {
  if (node.type === "leaf") {
    const tabs = node.tabs.filter((p) => knownPaths.has(p));
    // The main window always survives (it carries the Settings surface);
    // other empty windows are collapsed away.
    if (tabs.length === 0 && node.id !== MAIN_LEAF_ID) return null;
    const activeTabId =
      node.activeTabId !== null && tabs.includes(node.activeTabId)
        ? node.activeTabId
        : (tabs[0] ?? null);
    return { ...node, tabs, activeTabId };
  }
  const ratio = clamp(node.ratio, 0.05, 0.95);
  const a = sanitize(node.children[0], knownPaths);
  const b = sanitize(node.children[1], knownPaths);
  if (a === null) return b;
  if (b === null) return a;
  return { ...node, ratio, children: [a, b] };
}

/** Every tab path present in the tree. */
function collectTabs(node: EditorNode): string[] {
  if (node.type === "leaf") return [...node.tabs];
  return [...collectTabs(node.children[0]), ...collectTabs(node.children[1])];
}

export const useEditorLayout = create<EditorLayoutState>((set, get) => {
  /**
   * The persisted tree is only overwritten once the session restore has
   * applied it. Opening the session's files registers them in the fresh
   * single-window layout first; persisting at that point would clobber
   * the previous session's splits before `restore` could read them.
   */
  let hydrated = false;

  function persist() {
    if (!hydrated) return;
    try {
      const { layout, activeLeafId } = get();
      localStorage.setItem(
        LS_EDITOR_LAYOUT,
        JSON.stringify({ v: 1, root: layout, activeLeafId }),
      );
    } catch {
      /* quota/private mode: the layout is a convenience, not data */
    }
  }

  /** Keep `activeLeafId` pointing at a live leaf after tree surgery. */
  function refocus() {
    const { layout, activeLeafId } = get();
    if (findLeaf(layout, activeLeafId)) return;
    const ids = collectLeafIds(layout);
    if (ids.length > 0) set({ activeLeafId: ids[0]! });
  }

  return {
    layout: defaultRoot(),
    activeLeafId: MAIN_LEAF_ID,
    drag: null,
    preview: null,

    setActiveLeaf(id) {
      if (!findLeaf(get().layout, id)) return;
      set({ activeLeafId: id });
    },

    activateTab(leafId, path) {
      const leaf = findLeaf(get().layout, leafId);
      if (!leaf || !leaf.tabs.includes(path)) return;
      set({
        layout: updateLeaf(get().layout, leafId, (l) => ({
          ...l,
          activeTabId: path,
        })),
        activeLeafId: leafId,
        preview: null,
      });
      persist();
    },

    focusTab(path) {
      const leaf = findLeafByPath(get().layout, path);
      if (!leaf) return;
      if (leaf.activeTabId !== path) {
        set({
          layout: updateLeaf(get().layout, leaf.id, (l) => ({
            ...l,
            activeTabId: path,
          })),
        });
      }
      if (get().activeLeafId !== leaf.id) set({ activeLeafId: leaf.id });
      persist();
    },

    splitLeaf(leafId, zone, tabPath) {
      const target = findLeaf(get().layout, leafId);
      if (!target) return;
      // Defensive: a tab that no window owns must not be duplicated
      // into the new pane.
      if (tabPath && !findLeafByPath(get().layout, tabPath)) return;
      const direction = zoneToDirection(zone);
      // The tab that lands in the new pane may belong to the leaf being
      // split, or — when a drag drops on another window's edge — to a
      // different window. It is removed from whichever window owns it.
      const owner = tabPath ? findLeafByPath(get().layout, tabPath) : null;
      const ownerTabs = owner
        ? owner.tabs.filter((p) => p !== tabPath)
        : [];
      const ownerActive = owner
        ? owner.activeTabId === tabPath
          ? (ownerTabs[0] ?? null)
          : owner.activeTabId
        : null;
      const updatedOwner: EditorLeaf | null = owner
        ? { ...owner, tabs: ownerTabs, activeTabId: ownerActive }
        : null;
      // The leaf being split keeps its own tabs (when it is not the
      // tab's owner, nothing is taken from it).
      const targetTabs = owner === target ? ownerTabs : target.tabs;
      const targetActive = owner === target ? ownerActive : target.activeTabId;
      const newLeaf: EditorLeaf = {
        type: "leaf",
        id: makeLeafId(),
        tabs: tabPath ? [tabPath] : [],
        activeTabId: tabPath ?? null,
      };
      const updatedTarget: EditorLeaf = {
        ...target,
        tabs: targetTabs,
        activeTabId: targetActive,
      };
      // The new pane sits on the named side: first child for
      // left/top, second for right/bottom.
      const firstIsNew = zone === "left" || zone === "top";
      const children: [EditorNode, EditorNode] = firstIsNew
        ? [newLeaf, updatedTarget]
        : [updatedTarget, newLeaf];
      const split: EditorSplit = {
        type: "split",
        id: makeSplitId(),
        direction,
        ratio: 0.5,
        children,
      };
      let nextLayout: EditorNode =
        get().layout.type === "leaf" && target.id === get().layout.id
          ? split
          : updateLeaf(get().layout, leafId, () => split);
      if (updatedOwner && owner && owner.id !== target.id) {
        nextLayout = updateLeaf(nextLayout, owner.id, () => updatedOwner);
      }
      // The window left empty by the move is cleaned up (the main
      // window is kept — see removeLeaf).
      if (owner && ownerTabs.length === 0 && owner.id !== MAIN_LEAF_ID) {
        nextLayout = removeLeafFromTree(nextLayout, owner.id) ?? nextLayout;
      }
      set({ layout: nextLayout, activeLeafId: newLeaf.id, preview: null });
      persist();
    },

    moveTab(fromLeafId, path, toLeafId, index) {
      const src = findLeaf(get().layout, fromLeafId);
      const dst = findLeaf(get().layout, toLeafId);
      if (!src || !dst || src.id === dst.id) return;
      if (!src.tabs.includes(path)) return;
      const srcTabs = src.tabs.filter((p) => p !== path);
      const srcActive =
        src.activeTabId === path ? (srcTabs[0] ?? null) : src.activeTabId;
      const updatedSrc: EditorLeaf = {
        ...src,
        tabs: srcTabs,
        activeTabId: srcActive,
      };
      const dstTabs = [...dst.tabs];
      const at =
        typeof index === "number"
          ? clamp(index, 0, dstTabs.length)
          : dstTabs.length;
      dstTabs.splice(at, 0, path);
      const updatedDst: EditorLeaf = {
        ...dst,
        tabs: dstTabs,
        activeTabId: path,
      };
      let nextLayout = updateLeaf(
        updateLeaf(get().layout, fromLeafId, () => updatedSrc),
        toLeafId,
        () => updatedDst,
      );
      if (srcTabs.length === 0 && fromLeafId !== MAIN_LEAF_ID) {
        nextLayout = removeLeafFromTree(nextLayout, fromLeafId) ?? nextLayout;
      }
      set({ layout: nextLayout, activeLeafId: toLeafId, preview: null });
      persist();
    },

    reorderTab(leafId, path, targetPath, before) {
      const leaf = findLeaf(get().layout, leafId);
      if (!leaf || path === targetPath || !leaf.tabs.includes(path)) return;
      const tabs = leaf.tabs.filter((p) => p !== path);
      const idx = tabs.indexOf(targetPath);
      if (idx < 0) return;
      tabs.splice(before ? idx : idx + 1, 0, path);
      const updated: EditorLeaf = {
        ...leaf,
        tabs,
        activeTabId: leaf.activeTabId ?? (tabs[0] ?? null),
      };
      set({
        layout: updateLeaf(get().layout, leafId, () => updated),
        preview: null,
      });
      persist();
    },

    removeLeaf(leafId) {
      if (leafId === MAIN_LEAF_ID) return; // Settings surface lives here
      const layout = get().layout;
      const leaf = findLeaf(layout, leafId);
      if (!leaf) return;
      const siblingNode = findSiblingNode(layout, leafId);
      if (!siblingNode) return; // last window: nothing to migrate to
      // Tabs migrate into the sibling's first leaf (the sibling itself
      // may be a nested split).
      const sibling = firstLeaf(siblingNode);
      const siblingTabs = [...sibling.tabs, ...leaf.tabs];
      const updatedSibling: EditorLeaf = {
        ...sibling,
        tabs: siblingTabs,
        activeTabId: sibling.activeTabId ?? (leaf.tabs[0] ?? null),
      };
      let next = removeLeafFromTree(layout, leafId);
      if (!next) return;
      next = updateLeaf(next, sibling.id, () => updatedSibling);
      set({
        layout: next,
        activeLeafId:
          get().activeLeafId === leafId ? sibling.id : get().activeLeafId,
        preview: null,
      });
      persist();
    },

    setRatio(splitId, ratio, doPersist = true) {
      const clamped = clamp(ratio, 0.05, 0.95);
      const apply = (node: EditorNode): EditorNode => {
        if (node.type === "leaf") return node;
        if (node.id !== splitId) {
          return {
            ...node,
            children: [apply(node.children[0]), apply(node.children[1])],
          };
        }
        return { ...node, ratio: clamped };
      };
      set({ layout: apply(get().layout) });
      if (doPersist) persist();
    },

    registerTab(path) {
      const { layout, activeLeafId } = get();
      const leafId = findLeaf(layout, activeLeafId)
        ? activeLeafId
        : MAIN_LEAF_ID;
      const leaf = findLeaf(layout, leafId);
      if (!leaf || leaf.tabs.includes(path)) return;
      // openPath always makes the newly opened file the visible one, so
      // it also becomes this window's active tab.
      const updated: EditorLeaf = {
        ...leaf,
        tabs: [...leaf.tabs, path],
        activeTabId: path,
      };
      set({ layout: updateLeaf(layout, leafId, () => updated) });
      persist();
    },

    unregisterTab(path) {
      const leaf = findLeafByPath(get().layout, path);
      if (!leaf) return;
      const tabs = leaf.tabs.filter((p) => p !== path);
      const activeTabId =
        leaf.activeTabId === path ? (tabs[0] ?? null) : leaf.activeTabId;
      let next = updateLeaf(get().layout, leaf.id, (l) => ({
        ...l,
        tabs,
        activeTabId,
      }));
      // A window left empty by the move is cleaned up; the main window
      // is kept (its Settings surface must not vanish silently).
      if (tabs.length === 0 && leaf.id !== MAIN_LEAF_ID) {
        next = removeLeafFromTree(next, leaf.id) ?? next;
      }
      set({ layout: next });
      refocus();
      persist();
    },

    seedTabs(paths, activePath) {
      const { layout } = get();
      // Only fill a pristine single-window layout (mock seed, first run).
      if (layout.type !== "leaf" || layout.tabs.length > 0) return;
      const tabs = [...paths];
      set({
        layout: {
          ...layout,
          tabs,
          activeTabId:
            activePath !== null && tabs.includes(activePath)
              ? activePath
              : (tabs[0] ?? null),
        },
      });
      hydrated = true;
      persist();
    },

    restore(knownPaths) {
      const raw = localStorage.getItem(LS_EDITOR_LAYOUT);
      hydrated = true;
      const parsed = raw ? parseLayout(raw) : null;
      if (!parsed) {
        // No usable layout: keep the single window the session filled.
        persist();
        return;
      }
      let root = sanitize(parsed.root, knownPaths);
      if (!root) {
        persist();
        return;
      }
      // No id generated this session may collide with a restored one.
      bumpSequences(root);
      // A tab present in the session but missing from the persisted tree
      // (e.g. an interrupted write) still needs a home: main window.
      const placed = new Set(collectTabs(root));
      const missing = [...knownPaths].filter((p) => !placed.has(p));
      if (missing.length > 0) {
        root = updateLeaf(root, MAIN_LEAF_ID, (leaf) => ({
          ...leaf,
          tabs: [...leaf.tabs, ...missing],
          activeTabId: leaf.activeTabId ?? (missing[0] ?? null),
        }));
      }
      const activeLeafId = findLeaf(root, parsed.activeLeafId)
        ? parsed.activeLeafId
        : (collectLeafIds(root)[0] ?? MAIN_LEAF_ID);
      set({ layout: root, activeLeafId });
      persist();
    },

    setDrag(drag) {
      set({ drag });
    },

    setPreview(preview) {
      set({ preview });
    },

    persist,
  };
});

/**
 * Drag a splitter between two editor panes. Anchored on the live
 * container rect, clamped so every pane keeps EDITOR_SPLIT_MIN,
 * persist-on-release only when actually moved — the same pointer-
 * capture pattern the dock splitters use in layoutDrag.ts.
 */
export function startSplitDrag(
  splitId: string,
  event: ReactPointerEvent<HTMLDivElement>,
) {
  if (event.button !== 0) return;
  event.preventDefault();
  const handle = event.currentTarget;
  handle.setPointerCapture(event.pointerId);
  const container = handle.parentElement;
  if (!container) return;
  const horizontal = container.dataset.splitDir === "horizontal";
  let moved = false;

  const onMove = (ev: PointerEvent) => {
    moved = true;
    const rect = container.getBoundingClientRect();
    const size = horizontal ? rect.width : rect.height;
    const pos = horizontal ? ev.clientX - rect.left : ev.clientY - rect.top;
    const ratio = clamp(
      pos / Math.max(1, size),
      EDITOR_SPLIT_MIN / Math.max(1, size),
      1 - EDITOR_SPLIT_MIN / Math.max(1, size),
    );
    useEditorLayout.getState().setRatio(splitId, ratio, false);
  };
  const finish = () => {
    handle.removeEventListener("pointermove", onMove);
    handle.removeEventListener("pointerup", finish);
    handle.removeEventListener("pointercancel", finish);
    document.body.classList.remove(
      "splitting",
      "splitting-col",
      "splitting-row",
    );
    if (moved) useEditorLayout.getState().persist();
  };
  handle.addEventListener("pointermove", onMove);
  handle.addEventListener("pointerup", finish);
  handle.addEventListener("pointercancel", finish);
  document.body.classList.add(
    "splitting",
    horizontal ? "splitting-col" : "splitting-row",
  );
}
