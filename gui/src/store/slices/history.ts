import type { StateCreator } from "zustand";

import { api } from "../../api";
import type { AppState } from "../../store";
import type { HistoryEntry } from "../../types";

let saveChain: Promise<void> = Promise.resolve();

/**
 * Queue a full-history write. Mutations take their snapshot immediately and
 * writes land in mutation order; disk failures are non-fatal because the
 * next mutation rewrites the full current list.
 */
export function persistHistory(entries: HistoryEntry[]): void {
  const text = JSON.stringify(entries);
  saveChain = saveChain
    .then(() => api.saveHistory(text))
    .catch(() => {
      /* next mutation retries with the full current list */
    });
}

export interface HistorySlice {
  history: HistoryEntry[];
  selectedHistoryId: string | null;
  selectHistory: (id: string) => void;
  deleteHistory: (id: string) => void;
}

/** Global request history (not per-tab) and its selection. */
export const createHistorySlice: StateCreator<AppState, [], [], HistorySlice> = (set, get) => ({
  history: [],
  selectedHistoryId: null,

  selectHistory(id) {
    if (!get().history.some((entry) => entry.id === id)) return;
    set({ selectedHistoryId: id });
  },

  deleteHistory(id) {
    const next = get().history.filter((entry) => entry.id !== id);
    set({
      history: next,
      selectedHistoryId: get().selectedHistoryId === id ? null : get().selectedHistoryId,
    });
    persistHistory(next);
  },
});
