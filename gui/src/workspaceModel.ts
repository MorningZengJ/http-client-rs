import {
  normalizeWorkspaceModel,
  type TabNode,
  type TabsetNode,
  type WorkspaceModel,
  type WorkspaceNode,
} from "react-resizable-panels";

/** Tab id of the Settings surface; it is a normal, draggable tab. */
export const SETTINGS_TAB_ID = "__settings__";

/** Tab payload: file tabs carry their path; the settings tab is a singleton. */
export type TabData = { kind: "file"; path: string } | { kind: "settings" };

/** Which edge of a tabset's content area a split targets. */
export type SplitZone = "left" | "right" | "top" | "bottom";

/** Tab label without the file extension; falls back to the raw name if
 *  the whole name is an extension (e.g. ".env"). */
export const displayName = (name: string) => {
  const stripped = name.replace(/\.[^.]+$/, "");
  return stripped || name;
};

const basename = (path: string) => path.split(/[/\\]/).pop() ?? path;

/** A tab node for an open file. The tab id is the file path: it is
 *  globally unique and doubles as Monaco's model URI key. */
export const fileTabNode = (
  path: string,
  fileName?: string,
): TabNode<TabData> => ({
  id: path,
  title: fileName ?? basename(path),
  data: { kind: "file", path },
});

/** The Settings tab: a regular, draggable tab whose payload marks it. */
export const settingsTabNode = (title: string): TabNode<TabData> => ({
  id: SETTINGS_TAB_ID,
  title,
  data: { kind: "settings" },
});

/** Single-window model: every path in one root tabset. Used for the
 *  first run, a corrupt persisted payload, and the mock seed. */
export function buildDefaultModel(
  paths: string[],
  activePath: string | null,
): WorkspaceModel<TabData> {
  const tabs = paths.map((path) => fileTabNode(path));
  const selectedId =
    activePath !== null && tabs.some((tab) => tab.id === activePath)
      ? activePath
      : (tabs[0]?.id ?? undefined);
  return {
    version: 1,
    root: { type: "tabset", id: "root", tabs, selectedId },
  };
}

/** Every tab in the layout tree (floating tabsets included), in order. */
function collectTabs(model: WorkspaceModel<TabData>): TabNode<TabData>[] {
  const tabs: TabNode<TabData>[] = [];
  const walk = (node: WorkspaceNode<TabData>) => {
    if (node.type === "tabset") {
      tabs.push(...node.tabs);
      return;
    }
    for (const child of node.children) walk(child);
  };
  walk(model.root);
  for (const floating of model.floating ?? []) tabs.push(...floating.tabs);
  return tabs;
}

/** The first tabset in traversal order (the root window). */
function firstTabset(
  model: WorkspaceModel<TabData>,
): TabsetNode<TabData> | null {
  let found: TabsetNode<TabData> | null = null;
  const walk = (node: WorkspaceNode<TabData>) => {
    if (found || node.type === "tabset") {
      if (node.type === "tabset") found = node;
      return;
    }
    walk(node.children[0]);
  };
  walk(model.root);
  return found;
}

/** Look up a tabset by id (across the layout tree and floating windows). */
export function findTabsetById(
  model: WorkspaceModel<TabData>,
  id: string,
): TabsetNode<TabData> | null {
  let found: TabsetNode<TabData> | null = null;
  const walk = (node: WorkspaceNode<TabData>) => {
    if (found) return;
    if (node.type === "tabset") {
      if (node.id === id) found = node;
      return;
    }
    walk(node.children[0]);
    walk(node.children[1]);
  };
  walk(model.root);
  if (found) return found;
  return model.floating?.find((tabset) => tabset.id === id) ?? null;
}

/** The selected tab of a tabset, or null when none is selected. */
function selectedTabOf(
  tabset: TabsetNode<TabData>,
): TabNode<TabData> | null {
  return tabset.tabs.find((tab) => tab.id === tabset.selectedId) ?? null;
}

/**
 * The selected tab of one specific pane. A missing or empty pane yields
 * null — unlike `findSelectedTab` there is no first-tabset fallback, so
 * callers can tell "this pane has no file" from "fall back to another".
 */
export function findSelectedTabInTabset(
  model: WorkspaceModel<TabData>,
  tabsetId: string,
): TabNode<TabData> | null {
  const tabset = findTabsetById(model, tabsetId);
  return tabset ? selectedTabOf(tabset) : null;
}

/** The first tabset of the layout that isn't `id` (for "close window"). */
export function firstTabsetExcept(
  model: WorkspaceModel<TabData>,
  id: string,
): TabsetNode<TabData> | null {
  let found: TabsetNode<TabData> | null = null;
  const walk = (node: WorkspaceNode<TabData>) => {
    if (found) return;
    if (node.type === "tabset") {
      if (node.id !== id) found = node;
      return;
    }
    walk(node.children[0]);
    walk(node.children[1]);
  };
  walk(model.root);
  return found;
}

/** Every tab id in the model (floating tabsets included). */
export function collectModelTabIds(model: WorkspaceModel<TabData>): string[] {
  return collectTabs(model).map((tab) => tab.id);
}

/** The tab selected in the tabset the user most recently interacted
 *  with (falling back to the first tabset). */
export function findSelectedTab(
  model: WorkspaceModel<TabData>,
  activeTabsetId: string | null,
): TabNode<TabData> | null {
  const tabset =
    (activeTabsetId && findTabsetById(model, activeTabsetId)) ??
    firstTabset(model);
  return tabset ? selectedTabOf(tabset) : null;
}

/** Whether the model currently holds the Settings tab. */
export function hasSettingsTab(model: WorkspaceModel<TabData>): boolean {
  return collectTabs(model).some((tab) => tab.id === SETTINGS_TAB_ID);
}

/** Id of the root (first) tabset, used as the default add target. */
export function rootTabsetId(model: WorkspaceModel<TabData>): string | null {
  return firstTabset(model)?.id ?? null;
}

/**
 * Validate and clean a persisted workspace payload against the files
 * the session actually has open:
 * - a version other than 1, or a payload that isn't a valid model,
 *   yields null (the caller falls back to the default layout);
 * - file tabs whose path no longer exists are dropped;
 * - the Settings tab is always dropped (settingsOpen is not persisted,
 *   so a restart must never reopen the Settings surface);
 * - the library's normalization folds empty tabsets and merges splits.
 */
export function normalizePersistedModel(
  raw: string | null,
  knownPaths: Set<string>,
): WorkspaceModel<TabData> | null {
  if (!raw) return null;
  let parsed: unknown;
  try {
    parsed = JSON.parse(raw);
  } catch {
    return null;
  }
  return normalizeWorkspaceModel<TabData, unknown>(parsed, {
    mapTab: (tab) => {
      if (tab.id === SETTINGS_TAB_ID) return null;
      if (tab.data.kind === "file" && knownPaths.has(tab.id)) return tab;
      return null;
    },
  });
}

/** What a `"close"` change must route through the store instead of
 *  letting the workspace close the tabs itself: the Settings tab goes
 *  through `requestCloseSettings`, file tabs through `closeTab`. */
export type CloseRoute = { kind: "settings" } | { kind: "file"; path: string };

/**
 * Decide whether a user-initiated close must be intercepted. With any
 * removed tabs the close is blocked and every tab is routed through the
 * store's async flows, so file saves and the Settings dirty prompt keep
 * their single, consistent path.
 */
export function decideCloseInterception(
  removedTabs: TabNode<TabData>[],
): { block: boolean; route: CloseRoute[] } {
  const route: CloseRoute[] = removedTabs.map((tab) =>
    tab.id === SETTINGS_TAB_ID
      ? { kind: "settings" as const }
      : { kind: "file" as const, path: tab.id },
  );
  return { block: route.length > 0, route };
}

/**
 * Add the session's open files that the model is missing (e.g. an
 * interrupted persist) to the root tabset. Idempotent: paths already in
 * the model are left alone.
 */
export function reconcileModel(
  model: WorkspaceModel<TabData>,
  knownPaths: string[],
): WorkspaceModel<TabData> {
  const placed = new Set(collectModelTabIds(model));
  const missing = knownPaths.filter((path) => !placed.has(path));
  if (missing.length === 0) return model;
  const tabsetId = rootTabsetId(model);
  if (!tabsetId) return model;
  const add = (node: WorkspaceNode<TabData>): WorkspaceNode<TabData> => {
    if (node.type === "split") {
      return { ...node, children: node.children.map(add) };
    }
    if (node.id !== tabsetId) return node;
    const tabs = [...node.tabs, ...missing.map((path) => fileTabNode(path))];
    return {
      ...node,
      tabs,
      selectedId: node.selectedId ?? missing[0],
    };
  };
  return { ...model, root: add(model.root) };
}
