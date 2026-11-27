import { create } from "zustand";
import { useLayout } from "./layout";

/**
 * In-memory notification log (IDEA Event Log style) — a third store so
 * `notify()` can be called from `store.ts`, editor code and future sites
 * without circular imports (this module only depends on zustand and
 * layout.ts). Deliberately NOT persisted: entries die with the session,
 * which is also why the panel needs no day-group headers.
 *
 * Policy: only failures and warnings are recorded — a completed request
 * run is not news (its result lives in the Exchange/History panels).
 * Error/warning entries additionally enter a banner queue that renders
 * bottom-right; closing a banner does NOT mark the entry read.
 */

export type NotifyLevel = "info" | "success" | "warning" | "error";

export interface NotificationEntry {
  /** `${Date.now()}-${seq}` — module-level monotonic seq keeps ids unique. */
  id: string;
  level: NotifyLevel;
  /** Primary line. */
  title: string;
  /** Muted secondary line, truncated in the row; full text when expanded. */
  detail?: string;
  /** Origin tag rendered as a mono chip ("Run" | "Save"). */
  source?: string;
  /** Epoch ms (HistoryEntry.ranAt pattern). */
  at: number;
  read: boolean;
  /** Row detail disclosure in the notifications panel (session UI state,
   *  kept in the store so hiding the panel does not collapse it). */
  expanded: boolean;
}

/** HISTORY_CAP = 200 precedent; 100 keeps the badge math glanceable. */
export const NOTIFY_CAP = 100;
/** Floating banners visible at once; the rest wait in `bannerIds`. */
export const MAX_VISIBLE_BANNERS = 3;
/** Head-coalesce window: identical (level, title, source) within this
 *  window replaces the head row instead of pushing a new one, so rapid
 *  failure bursts collapse into one entry (and one banner slot). */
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
  /** Ids of error/warning entries waiting for a banner slot, oldest
   *  first. Only the first MAX_VISIBLE_BANNERS are rendered. */
  bannerIds: string[];
  /** Append (or coalesce onto the head); returns the entry id. */
  notify: (input: NotifyInput) => string;
  dismiss: (id: string) => void;
  clearAll: () => void;
  markAllRead: () => void;
  /** Close one floating banner without touching its log entry. */
  closeBanner: (id: string) => void;
  toggleExpanded: (id: string) => void;
}

export const useNotifications = create<NotificationsState>((set, get) => ({
  entries: [],
  bannerIds: [],
  notify: (input) => {
    const now = Date.now();
    const id = `${now}-${++seq}`;
    // Panel open = the user is looking at it: create read so no stale
    // "1 unread" accrues while they watch. Hidden → unread → stripe badge.
    const panelOpen = useLayout.getState().visible.notifications;
    // Info entries stay in the log only; banners are for errors/warnings.
    const wantsBanner = input.level === "error" || input.level === "warning";
    const entry: NotificationEntry = {
      id,
      level: input.level,
      title: input.title,
      detail: input.detail,
      source: input.source,
      at: now,
      read: panelOpen,
      expanded: false,
    };
    /** Drop ids whose entry fell out of NOTIFY_CAP, then append (once)
     *  the new/merged entry when it is banner-eligible. */
    const enqueue = (entryId: string, entries: NotificationEntry[]) => {
      const kept = new Set(entries.map((e) => e.id));
      const ids = get().bannerIds.filter((b) => kept.has(b));
      if (!wantsBanner || ids.includes(entryId)) return ids;
      return [...ids, entryId];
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
      // repeat is news again), latest detail wins. A previously closed
      // banner is re-queued by enqueue(); an open one keeps its slot.
      const merged: NotificationEntry = {
        ...head,
        at: now,
        read: panelOpen,
        detail: entry.detail ?? head.detail,
      };
      const entries = [merged, ...get().entries.slice(1)];
      set({ entries, bannerIds: enqueue(head.id, entries) });
      return head.id;
    }
    const entries = [entry, ...get().entries].slice(0, NOTIFY_CAP);
    set({ entries, bannerIds: enqueue(entry.id, entries) });
    return id;
  },
  dismiss: (id) =>
    set({
      entries: get().entries.filter((e) => e.id !== id),
      bannerIds: get().bannerIds.filter((b) => b !== id),
    }),
  clearAll: () => set({ entries: [], bannerIds: [] }),
  markAllRead: () => {
    if (get().entries.every((e) => e.read)) return;
    set({ entries: get().entries.map((e) => ({ ...e, read: true })) });
  },
  closeBanner: (id) =>
    set({ bannerIds: get().bannerIds.filter((b) => b !== id) }),
  toggleExpanded: (id) =>
    set({
      entries: get().entries.map((e) =>
        e.id === id ? { ...e, expanded: !e.expanded } : e,
      ),
    }),
}));

/** Derived unread count — returns a primitive so subscribers only
 *  re-render when the number changes. */
export const useUnreadCount = () =>
  useNotifications((s) => s.entries.reduce((n, e) => n + (e.read ? 0 : 1), 0));

/** Error banners currently shown or queued. The status bar's Error lamp
 *  follows the live banner state (opening the log must not hide the
 *  fact that an error banner is still on screen); unread badges use
 *  useUnreadCount instead. */
export const useActiveErrorCount = () =>
  useNotifications((s) =>
    s.bannerIds.reduce((n, id) => {
      const entry = s.entries.find((e) => e.id === id);
      return n + (entry?.level === "error" ? 1 : 0);
    }, 0),
  );

/** Standalone entry point for call sites (store actions, editor code):
 *  `notify({ level, title, … })` without touching the hook. */
export function notify(input: NotifyInput): string {
  return useNotifications.getState().notify(input);
}
