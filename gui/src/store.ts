import { create } from "zustand";
import { open as openDialog, message } from "@tauri-apps/plugin-dialog";
import { api } from "./api";
import type { Diagnostic, RequestSummary, RunResult, WorkspaceNode } from "./types";

/**
 * Placeholder ignore list for workspace scans. The backend takes this as
 * a parameter (no hardcoded policy there); when the GUI settings page
 * ships it will read the user's configuration instead of this default.
 */
export const DEFAULT_IGNORED_DIRS = [
  "node_modules",
  "target",
  "dist",
  "build",
  "__pycache__",
  ".idea",
];

const LS_ROOTS = "httpc.workspaceRoots";
const LS_LAST_FILE = "httpc.lastFile";

export interface AppState {
  /** Absolute path of the open `.http` file. */
  filePath: string | null;
  /** Display name (basename) of the open file. */
  fileName: string | null;
  content: string;
  dirty: boolean;
  requests: RequestSummary[];
  selectedIndex: number | null;
  environments: string[];
  activeEnv: string | null;
  diagnostics: Diagnostic[];
  results: RunResult[];
  running: boolean;
  error: string | null;

  /** Mounted workspace folders (absolute paths). */
  workspaceRoots: string[];
  /** Scanned tree for `workspaceRoots`. */
  workspace: WorkspaceNode[];

  restoreSession: () => Promise<void>;
  openPath: (path: string) => Promise<void>;
  /** Open a file from the workspace tree, confirming unsaved changes. */
  openTreeFile: (path: string) => Promise<void>;
  addFolder: () => Promise<void>;
  removeFolder: (path: string) => Promise<void>;
  rescanWorkspace: () => Promise<void>;
  setContent: (content: string) => void;
  selectRequest: (index: number) => void;
  setActiveEnv: (env: string | null) => void;
  runSelected: () => Promise<void>;
  runAll: () => Promise<void>;
  save: () => Promise<void>;
  clearError: () => void;
}

/** Debounce handle for the analyze refresh (list + diagnostics). */
let refreshTimer: ReturnType<typeof setTimeout> | null = null;

export const useStore = create<AppState>((set, get) => {
  /** Re-parse the buffer: refresh the request list and diagnostics. */
  function scheduleRefresh(): void {
    if (refreshTimer) clearTimeout(refreshTimer);
    refreshTimer = setTimeout(() => {
      refreshTimer = null;
      void refreshNow();
    }, 250);
  }

  async function refreshNow(): Promise<void> {
    const { filePath, content, activeEnv } = get();
    if (!filePath) return;
    try {
      const requests = await api.listRequests(filePath, content);
      set({ requests });
    } catch {
      // Buffer does not parse (mid-edit): keep the last good list;
      // diagnostics below explain what is wrong.
    }
    try {
      const diagnostics = await api.diagnostics(filePath, content, activeEnv);
      set({ diagnostics });
    } catch {
      set({ diagnostics: [] });
    }
  }

  async function execute(options: {
    name?: string | null;
    index?: number | null;
    all: boolean;
  }): Promise<void> {
    const { filePath, content, activeEnv, running } = get();
    if (!filePath || running) return;
    set({ running: true, error: null });
    try {
      const results = await api.run({
        path: filePath,
        content,
        name: options.name ?? null,
        index: options.index ?? null,
        all: options.all,
        environment: activeEnv,
      });
      set({ results });
      // `>>` files and session values may have changed; re-analyze.
      scheduleRefresh();
    } catch (error) {
      set({ error: String(error) });
    } finally {
      set({ running: false });
    }
  }

  async function rescan(): Promise<void> {
    const roots = get().workspaceRoots;
    if (roots.length === 0) {
      set({ workspace: [] });
      return;
    }
    try {
      const workspace = await api.scanWorkspace(roots, DEFAULT_IGNORED_DIRS);
      set({ workspace });
    } catch (error) {
      set({ error: String(error) });
    }
  }

  return {
    filePath: null,
    fileName: null,
    content: "",
    dirty: false,
    requests: [],
    selectedIndex: null,
    environments: [],
    activeEnv: null,
    diagnostics: [],
    results: [],
    running: false,
    error: null,
    workspaceRoots: [],
    workspace: [],

    async restoreSession() {
      try {
        const rawRoots = localStorage.getItem(LS_ROOTS);
        if (rawRoots) {
          const roots: unknown = JSON.parse(rawRoots);
          if (Array.isArray(roots)) {
            set({ workspaceRoots: roots.filter((r): r is string => typeof r === "string") });
            await rescan();
          }
        }
        const lastFile = localStorage.getItem(LS_LAST_FILE);
        if (lastFile) {
          await get().openPath(lastFile);
          if (get().filePath !== lastFile) {
            // The file is gone or unreadable — forget it quietly.
            get().clearError();
            localStorage.removeItem(LS_LAST_FILE);
          }
        }
      } catch {
        // Corrupt localStorage entries are not worth surfacing.
      }
    },

    async openPath(path) {
      try {
        const opened = await api.openFile(path);
        localStorage.setItem(LS_LAST_FILE, path);
        set({
          filePath: opened.path,
          fileName: opened.path.split(/[\\/]/).pop() ?? opened.path,
          content: opened.content,
          dirty: false,
          requests: opened.requests,
          selectedIndex: opened.requests.length > 0 ? 0 : null,
          environments: opened.environments,
          activeEnv: opened.active_environment,
          diagnostics: [],
          results: [],
          error: null,
        });
        scheduleRefresh();
      } catch (error) {
        set({ error: String(error) });
      }
    },

    async openTreeFile(path) {
      const { filePath, dirty, fileName } = get();
      if (filePath === path) return;
      if (dirty && filePath) {
        const choice = await message(
          `Save changes to ${fileName} before opening another file?`,
          {
            title: "Unsaved changes",
            kind: "warning",
            buttons: { yes: "Save", no: "Discard", cancel: "Cancel" },
          },
        );
        if (choice !== "Save" && choice !== "Discard") return;
        if (choice === "Save") {
          await get().save();
          if (get().dirty) return; // save failed; error banner already shown
        }
      }
      await get().openPath(path);
    },

    async addFolder() {
      try {
        const selected = await openDialog({
          directory: true,
          multiple: false,
          title: "Add workspace folder",
        });
        if (typeof selected !== "string") return;
        const roots = get().workspaceRoots;
        if (roots.includes(selected)) return;
        const next = [...roots, selected];
        localStorage.setItem(LS_ROOTS, JSON.stringify(next));
        set({ workspaceRoots: next });
        await rescan();
      } catch (error) {
        set({ error: String(error) });
      }
    },

    async removeFolder(path) {
      const next = get().workspaceRoots.filter((root) => root !== path);
      localStorage.setItem(LS_ROOTS, JSON.stringify(next));
      set({ workspaceRoots: next });
      await rescan();
    },

    rescanWorkspace: rescan,

    setContent(content) {
      set({ content, dirty: true });
      scheduleRefresh();
    },

    selectRequest(index) {
      set({ selectedIndex: index });
    },

    setActiveEnv(env) {
      set({ activeEnv: env });
      scheduleRefresh();
    },

    runSelected() {
      const { selectedIndex, requests } = get();
      if (selectedIndex == null) {
        return execute({ all: false });
      }
      const selected = requests[selectedIndex];
      return selected
        ? execute({ index: selected.index, all: false })
        : execute({ all: false });
    },

    runAll() {
      return execute({ all: true });
    },

    async save() {
      const { filePath, content } = get();
      if (!filePath) return;
      try {
        await api.saveFile(filePath, content);
        set({ dirty: false });
      } catch (error) {
        set({ error: String(error) });
      }
    },

    clearError() {
      set({ error: null });
    },
  };
});
