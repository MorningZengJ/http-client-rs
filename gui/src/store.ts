import { create } from "zustand";
import { api } from "./api";
import type { Diagnostic, RequestSummary, RunResult } from "./types";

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

  openPath: (path: string) => Promise<void>;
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

    async openPath(path) {
      try {
        const opened = await api.openFile(path);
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
        // Nothing selected: run the first request.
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
