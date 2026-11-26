import { create } from "zustand";
import { useLayout } from "./layout";

/**
 * In-memory notification log (IDEA Event Log style) — a third store so
 * `notify()` can be called from `store.ts`, editor code and future sites
 * without circular imports (this module only depends on zustand and
 * layout.ts). Deliberately NOT persisted: entries die with the session,
 * which is also why the panel needs no day-group headers.
 */

export type NotifyLevel = "info" | "success" | "warning" | "error";

export interface NotificationEntry {
  /** `${Date.now()}-${seq}` — module-level monotonic seq keeps ids unique. */
  id: string;
  level: NotifyLevel;
  /** Primary line. */
  title: string;
  /** Muted secondary line, truncated in the row (full text on hover). */
  detail?: string;
  /** Origin tag rendered as a mono chip ("Run" | "Save"). */
  source?: string;
  /** Epoch ms (HistoryEntry.ranAt pattern). */
  at: number;
  read: boolean;
}

/** HISTORY_CAP = 200 precedent; 100 keeps the badge math glanceable. */
export const NOTIFY_CAP = 100;
/** Head-coalesce window: identical (level, title, source) within this
 *  window replaces the head row instead of pushing a new one, so rapid
 *  re-runs and multi-file save-failure bursts collapse into one entry. */
const COALESCE_MS = 3000;

let seq = 0;

export interface NotifyInput {
  level: NotifyLevel;
  title: string;
  detail?: string;
  source?: string;
}

interface NotificationsState {
  /** Newest first. */
  entries: NotificationEntry[];
  /** Append (or coalesce onto the head); returns the entry id. */
  notify: (input: NotifyInput) => string;
  dismiss: (id: string) => void;
  clearAll: () => void;
  markAllRead: () => void;
}

export const useNotifications = create<NotificationsState>((set, get) => ({
  entries: [],
  notify: (input) => {
    const now = Date.now();
    const id = `${now}-${++seq}`;
    // Panel open = the user is looking at it: create read so no stale
    // "1 unread" accrues while they watch. Hidden → unread → stripe badge.
    const panelOpen = useLayout.getState().visible.notifications;
    const entry: NotificationEntry = {
      id,
      level: input.level,
      title: input.title,
      detail: input.detail,
      source: input.source,
      at: now,
      read: panelOpen,
    };
    const head = get().entries[0];
    if (
      head &&
      head.level === entry.level &&
      head.title === entry.title &&
      head.source === entry.source &&
      now - head.at < COALESCE_MS
    ) {
      // Refresh the head: newer timestamp, back to unread (a coalesced
      // repeat is news again), latest detail wins.
      const merged: NotificationEntry = {
        ...head,
        at: now,
        read: panelOpen,
        detail: entry.detail ?? head.detail,
      };
      set({ entries: [merged, ...get().entries.slice(1)] });
      return head.id;
    }
    set({ entries: [entry, ...get().entries].slice(0, NOTIFY_CAP) });
    return id;
  },
  dismiss: (id) =>
    set({ entries: get().entries.filter((e) => e.id !== id) }),
  clearAll: () => set({ entries: [] }),
  markAllRead: () => {
    if (get().entries.every((e) => e.read)) return;
    set({ entries: get().entries.map((e) => ({ ...e, read: true })) });
  },
}));

/** Derived unread count — returns a primitive so subscribers only
 *  re-render when the number changes. */
export const useUnreadCount = () =>
  useNotifications((s) => s.entries.reduce((n, e) => n + (e.read ? 0 : 1), 0));

/** Standalone entry point for call sites (store actions, editor code):
 *  `notify({ level, title, … })` without touching the hook. */
export function notify(input: NotifyInput): string {
  return useNotifications.getState().notify(input);
}
