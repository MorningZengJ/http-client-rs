import type { StateCreator } from "zustand";

import { api } from "../../api";
import { encodeHistoryFile } from "../../historyFile";
import i18n from "../../i18n";
import { notify } from "../../notifications";
import type { AppState } from "../types";
import type { HistoryEntry } from "../../types";

/** Coalesce bursts of runs into one disk write. */
const SAVE_DEBOUNCE_MS = 750;
/** Never postpone a pending write longer than this. */
const SAVE_MAX_WAIT_MS = 3000;

let saveChain: Promise<void> = Promise.resolve();
let saveTimer: ReturnType<typeof setTimeout> | null = null;
let pendingSince: number | null = null;
let latest: HistoryEntry[] = [];
let dirty = false;
let failureNotified = false;

/**
 * Queue a full-history write. Mutations take their snapshot immediately
 * and writes land in mutation order; consecutive runs are debounced so a
 * `run_all` batch does not stringify the whole history on every request.
 * Disk failures are surfaced once instead of being swallowed — the next
 * mutation retries with the full current list.
 */
export function persistHistory(entries: HistoryEntry[]): void {
  latest = entries;
  dirty = true;
  const now = Date.now();
  pendingSince ??= now;
  if (saveTimer !== null) clearTimeout(saveTimer);
  const maxWaitLeft = SAVE_MAX_WAIT_MS - (now - pendingSince);
  const delay = Math.max(0, Math.min(SAVE_DEBOUNCE_MS, maxWaitLeft));
  saveTimer = setTimeout(flushHistory, delay);
}

/** Write any pending snapshot immediately (unload / tests). */
export function flushHistory(): void {
  if (saveTimer !== null) {
    clearTimeout(saveTimer);
    saveTimer = null;
  }
  pendingSince = null;
  if (!dirty) return;
  dirty = false;
  const text = encodeHistoryFile(latest);
  saveChain = saveChain.then(async () => {
    try {
      await api.saveHistory(text);
      failureNotified = false;
    } catch {
      // One retry; then report once so the UI can warn the user.
      try {
        await api.saveHistory(text);
        failureNotified = false;
      } catch {
        if (!failureNotified) {
          failureNotified = true;
          notify({
            level: "error",
            title: i18n.t("history.saveFailedTitle"),
            detail: i18n.t("history.saveFailedDetail"),
            source: i18n.t("source.history"),
          });
        }
      }
    }
  });
}

/** Reset module-level debounce state between unit tests. */
export function resetHistoryPersistenceForTests(): void {
  if (saveTimer !== null) clearTimeout(saveTimer);
  saveTimer = null;
  pendingSince = null;
  latest = [];
  dirty = false;
  failureNotified = false;
  saveChain = Promise.resolve();
}

if (typeof window !== "undefined") {
  window.addEventListener("beforeunload", flushHistory);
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
