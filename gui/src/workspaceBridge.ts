import {
  type TabDropTarget,
  type WorkspaceImperativeHandle,
  type WorkspaceModel,
} from "react-resizable-panels";
import {
  SETTINGS_TAB_ID,
  fileTabNode,
  hasSettingsTab,
  rootTabsetId,
  settingsTabNode,
  type SplitZone,
  type TabData,
} from "./workspaceModel";

/** The Workspace's imperative API, as far as the store needs it. */
export type WorkspaceApi = WorkspaceImperativeHandle<TabData, unknown>;

/** localStorage key of the persisted workspace model. */
const LS_WORKSPACE = "httpc.workspace";

/** The Workspace host injects its imperative handle here on mount. */
let workspaceRef: WorkspaceApi | null = null;

/** True while the startup session restore is adding tabs; the host
 *  calls addTab for every opened file, and those must not overwrite the
 *  persisted layout before it has been restored. */
let bootstrapping = false;

export function setWorkspaceRef(ref: WorkspaceApi | null): void {
  workspaceRef = ref;
}

export function getWorkspaceRef(): WorkspaceApi | null {
  return workspaceRef;
}

export function setBootstrapping(on: boolean): void {
  bootstrapping = on;
}

export function isBootstrapping(): boolean {
  return bootstrapping;
}

/** Tabset a new tab lands in: the active tabset, else the root one. */
function defaultTabsetId(): string | undefined {
  const ref = workspaceRef;
  if (!ref) return undefined;
  const active = ref.getActiveTabsetId();
  if (active) return active;
  const model = ref.getModel();
  return model ? (rootTabsetId(model) ?? undefined) : undefined;
}

/**
 * The store's only way to drive the Workspace's layout model. All
 * commands are safe no-ops until the host has injected the handle
 * (e.g. before mount or in tests), so callers never need null checks.
 */
export const workspaceBridge = {
  /** Add an open file as a tab (the library selects it by default). */
  addTab(path: string, fileName?: string, tabsetId?: string): void {
    if (bootstrapping) return;
    workspaceRef?.addTab(fileTabNode(path, fileName), {
      tabsetId: tabsetId ?? defaultTabsetId(),
    });
  },

  /** Open (or focus) the Settings tab in the active tabset. */
  addSettingsTab(title: string, tabsetId?: string): void {
    const ref = workspaceRef;
    if (!ref) return;
    if (hasSettingsTab(ref.getModel())) {
      ref.selectTab(SETTINGS_TAB_ID);
      return;
    }
    ref.addTab(settingsTabNode(title), {
      tabsetId: tabsetId ?? defaultTabsetId(),
    });
    ref.selectTab(SETTINGS_TAB_ID);
  },

  /** Close a tab. Imperative: bypasses the user-close interception. */
  closeTab(id: string): void {
    workspaceRef?.closeTab(id);
  },

  selectTab(id: string): void {
    workspaceRef?.selectTab(id);
  },

  closeTabset(id: string): void {
    workspaceRef?.closeTabset(id);
  },

  moveTab(id: string, target: TabDropTarget): void {
    workspaceRef?.moveTab(id, target);
  },

  /** Split `tabId`'s tabset along `zone` (region = edge of content). */
  splitActiveTab(tabId: string, zone: SplitZone, tabsetId: string): void {
    workspaceRef?.moveTab(tabId, { region: zone, tabsetId });
  },

  floatTab(id: string): void {
    workspaceRef?.floatTab(id);
  },

  getActiveTabsetId(): string | null {
    return workspaceRef?.getActiveTabsetId() ?? null;
  },

  getModel(): WorkspaceModel<TabData> | null {
    return workspaceRef?.getModel() ?? null;
  },

  /** Replace the model (startup restore only). */
  setModel(model: WorkspaceModel<TabData>): void {
    workspaceRef?.setModel(model);
  },
};

/** Read the persisted workspace model, if any. */
export function loadPersistedModel(): string | null {
  try {
    return localStorage.getItem(LS_WORKSPACE);
  } catch {
    return null;
  }
}

let persistTimer: ReturnType<typeof setTimeout> | null = null;
let pendingModel: WorkspaceModel<TabData> | null = null;

/** Debounced write of the workspace model (layout changes are frequent
 *  during drags and tab moves; only the final state is worth saving). */
export function schedulePersist(model: WorkspaceModel<TabData>): void {
  pendingModel = model;
  if (persistTimer) clearTimeout(persistTimer);
  persistTimer = setTimeout(() => {
    persistTimer = null;
    flushPersist();
  }, 300);
}

/** Write the latest model immediately (called before the window unloads). */
export function flushPersist(): void {
  if (!pendingModel) return;
  const model = pendingModel;
  pendingModel = null;
  if (persistTimer) {
    clearTimeout(persistTimer);
    persistTimer = null;
  }
  try {
    localStorage.setItem(LS_WORKSPACE, JSON.stringify(model));
  } catch {
    // Quota/private mode: the layout is a convenience, not data.
  }
}
