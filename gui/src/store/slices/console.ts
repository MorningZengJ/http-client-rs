import type { StateCreator } from "zustand";

import { appendConsoleEntry, type ScriptConsoleEntry } from "../../consolePayload";
import { useLayout } from "../../layout";
import type { AppState } from "../../store";

export interface ConsoleSlice {
  scriptConsole: ScriptConsoleEntry[];
  scriptConsoleUnread: boolean;
  openScriptConsole: (state: ScriptConsoleEntry) => void;
  setScriptConsole: (state: ScriptConsoleEntry) => void;
  clearScriptConsole: () => void;
  markScriptConsoleRead: () => void;
}

/** Script-console state and actions. Leaf slice: it only touches its own
 * fields plus the layout store, never another slice's internals. */
export const createConsoleSlice: StateCreator<AppState, [], [], ConsoleSlice> = (set, get) => ({
  scriptConsole: [],
  scriptConsoleUnread: false,

  /** Append an entry and reveal the console tool window. */
  openScriptConsole(state) {
    set({
      scriptConsole: appendConsoleEntry(get().scriptConsole, state),
      scriptConsoleUnread: false,
    });
    const layout = useLayout.getState();
    if (!layout.visible.console) layout.toggleTool("console");
  },

  /** Append an entry without revealing the window; a hidden window grows
   *  a dot badge instead. */
  setScriptConsole(state) {
    set({
      scriptConsole: appendConsoleEntry(get().scriptConsole, state),
      scriptConsoleUnread: !useLayout.getState().visible.console,
    });
  },

  clearScriptConsole() {
    set({ scriptConsole: [], scriptConsoleUnread: false });
  },

  markScriptConsoleRead() {
    if (!get().scriptConsoleUnread) return;
    set({ scriptConsoleUnread: false });
  },
});
