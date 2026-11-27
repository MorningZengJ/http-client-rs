import { beforeEach, describe, expect, it, vi } from "vitest";

// notifications.ts only needs `visible.notifications` from the layout
// store; mocking it keeps this a pure store test (no React/icons load).
vi.mock("./layout", () => ({
  useLayout: {
    getState: () => ({ visible: { notifications: false } }),
  },
}));

import {
  MAX_VISIBLE_BANNERS,
  NOTIFY_CAP,
  useNotifications,
  type NotifyInput,
} from "./notifications";

const notify = (input: NotifyInput) =>
  useNotifications.getState().notify(input);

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
    const ids = ["e1", "e2", "e3", "e4", "e5"].map((title) =>
      notify({ level: "error", title }),
    );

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
