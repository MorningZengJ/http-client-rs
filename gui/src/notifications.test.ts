// @vitest-environment jsdom
import { act, renderHook } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

// notifications.ts only needs `visible.notifications` from the layout
// store; mocking it keeps this a pure store test (no React/icons load).
const { layoutState } = vi.hoisted(() => ({
  layoutState: { visible: { notifications: false } },
}));
vi.mock("./layout", () => ({
  useLayout: {
    getState: () => ({ visible: layoutState.visible }),
  },
}));

import {
  MAX_VISIBLE_BANNERS,
  NOTIFY_CAP,
  useActiveErrorCount,
  useNotifications,
  useUnreadCount,
  type NotifyInput,
} from "./notifications";

const notify = (input: NotifyInput) => useNotifications.getState().notify(input);

beforeEach(() => {
  useNotifications.setState({ entries: [], bannerIds: [] });
});

describe("notifications store", () => {
  it("queues banners for errors and warnings only", () => {
    const infoId = notify({ level: "info", title: "info" });
    const successId = notify({ level: "success", title: "success" });
    const warnId = notify({ level: "warning", title: "warn" });
    const errorId = notify({ level: "error", title: "error" });

    const state = useNotifications.getState();
    expect(state.entries.map((entry) => entry.id)).toEqual(
      expect.arrayContaining([infoId, successId, warnId, errorId]),
    );
    expect(state.bannerIds).toEqual([warnId, errorId]);
  });

  it("renders at most MAX_VISIBLE_BANNERS and promotes the next on close", () => {
    const ids = ["e1", "e2", "e3", "e4", "e5"].map((title) => notify({ level: "error", title }));

    const state = useNotifications.getState();
    expect(state.bannerIds).toEqual(ids);
    expect(state.bannerIds.slice(0, MAX_VISIBLE_BANNERS)).toEqual(
      ids.slice(0, MAX_VISIBLE_BANNERS),
    );

    state.closeBanner(ids[0]);
    const after = useNotifications.getState();
    expect(after.bannerIds).toEqual(ids.slice(1));
    // The queued 4th entry has moved into the visible window.
    expect(after.bannerIds.slice(0, MAX_VISIBLE_BANNERS)).toEqual(
      ids.slice(1, MAX_VISIBLE_BANNERS + 1),
    );
    // Closing a banner must not acknowledge the log entry.
    expect(after.entries.some((entry) => entry.id === ids[0])).toBe(true);
  });

  it("coalesces repeats: one entry, one banner, expansion preserved", () => {
    const id = notify({
      level: "error",
      title: "Request failed",
      detail: "first",
      source: "Run",
    });
    useNotifications.getState().toggleExpanded(id);

    const repeated = notify({
      level: "error",
      title: "Request failed",
      detail: "second",
      source: "Run",
    });

    const state = useNotifications.getState();
    expect(repeated).toBe(id);
    expect(state.entries).toHaveLength(1);
    expect(state.entries[0].detail).toBe("second");
    expect(state.entries[0].expanded).toBe(true);
    expect(state.bannerIds).toEqual([id]);
  });

  it("re-queues a closed banner when the same error repeats", () => {
    const id = notify({
      level: "error",
      title: "Request failed",
      detail: "first",
      source: "Run",
    });
    useNotifications.getState().closeBanner(id);
    expect(useNotifications.getState().bannerIds).toEqual([]);

    expect(
      notify({
        level: "error",
        title: "Request failed",
        detail: "again",
        source: "Run",
      }),
    ).toBe(id);
    expect(useNotifications.getState().bannerIds).toEqual([id]);
  });

  it("dismiss and clearAll drop banner ids too", () => {
    const a = notify({ level: "error", title: "a" });
    const b = notify({ level: "warning", title: "b" });

    useNotifications.getState().dismiss(a);
    let state = useNotifications.getState();
    expect(state.entries.some((entry) => entry.id === a)).toBe(false);
    expect(state.bannerIds).toEqual([b]);

    useNotifications.getState().clearAll();
    state = useNotifications.getState();
    expect(state.entries).toEqual([]);
    expect(state.bannerIds).toEqual([]);
  });

  it("keeps banner ids pointing at live entries when the log is capped", () => {
    for (let i = 0; i < NOTIFY_CAP + 1; i++) {
      notify({ level: "error", title: `error ${i}` });
    }
    const state = useNotifications.getState();
    expect(state.entries).toHaveLength(NOTIFY_CAP);
    const live = new Set(state.entries.map((entry) => entry.id));
    expect(state.bannerIds.every((id) => live.has(id))).toBe(true);
  });
});

describe("notification log boundaries", () => {
  beforeEach(() => {
    layoutState.visible.notifications = false;
    vi.useRealTimers();
  });

  it("keeps info and success entries in the log without a banner", () => {
    const info = notify({ level: "info", title: "info" });
    const success = notify({ level: "success", title: "success" });

    expect(useNotifications.getState().entries.map((e) => e.id)).toEqual([success, info]);
    expect(useNotifications.getState().bannerIds).toEqual([]);
  });

  it("creates entries read while the panel is open", () => {
    layoutState.visible.notifications = true;
    const id = notify({ level: "error", title: "boom" });
    const entry = useNotifications.getState().entries.find((e) => e.id === id)!;
    expect(entry.read).toBe(true);
    expect(useNotifications.getState().bannerIds).toEqual([id]);
  });

  it("coalesces only inside the 3s window and only for the same key", () => {
    vi.useFakeTimers();
    vi.setSystemTime(1_000);

    const first = notify({ level: "error", title: "same", source: "run" });
    vi.setSystemTime(1_000 + 2_999);
    const merged = notify({ level: "error", title: "same", source: "run" });
    expect(merged).toBe(first);
    expect(useNotifications.getState().entries).toHaveLength(1);

    vi.setSystemTime(1_000 + 2_999 + 3_000);
    const later = notify({ level: "error", title: "same", source: "run" });
    expect(later).not.toBe(first);
    expect(useNotifications.getState().entries).toHaveLength(2);

    const otherSource = notify({ level: "error", title: "same", source: "save" });
    expect(otherSource).not.toBe(later);
    expect(useNotifications.getState().entries).toHaveLength(3);
  });

  it("marks all entries read and toggles row expansion", () => {
    const first = notify({ level: "warning", title: "one" });
    notify({ level: "error", title: "two" });
    expect(useNotifications.getState().entries.every((e) => e.read)).toBe(false);

    useNotifications.getState().markAllRead();
    expect(useNotifications.getState().entries.every((e) => e.read)).toBe(true);

    useNotifications.getState().toggleExpanded(first);
    expect(useNotifications.getState().entries.find((e) => e.id === first)!.expanded).toBe(true);
    useNotifications.getState().toggleExpanded(first);
    expect(useNotifications.getState().entries.find((e) => e.id === first)!.expanded).toBe(false);
  });

  it("closes a banner without removing its log entry", () => {
    const id = notify({ level: "error", title: "boom" });
    useNotifications.getState().closeBanner(id);
    expect(useNotifications.getState().bannerIds).toEqual([]);
    expect(useNotifications.getState().entries.some((e) => e.id === id)).toBe(true);
  });
});

describe("notification derived counters", () => {
  it("counts unread entries and stops at the early return", () => {
    notify({ level: "error", title: "e1" });
    notify({ level: "warning", title: "w1" });
    notify({ level: "info", title: "i1" });

    const { result } = renderHook(() => useUnreadCount());
    expect(result.current).toBe(3);

    act(() => useNotifications.getState().markAllRead());
    expect(result.current).toBe(0);

    // Already all read: the second call returns without publishing.
    act(() => useNotifications.getState().markAllRead());
    expect(result.current).toBe(0);
  });

  it("counts active error banners as they close", () => {
    const errorId = notify({ level: "error", title: "boom" });
    notify({ level: "warning", title: "warn" });

    const { result } = renderHook(() => useActiveErrorCount());
    expect(result.current).toBe(1);

    act(() => useNotifications.getState().closeBanner(errorId));
    expect(result.current).toBe(0);
  });
});
