import { beforeEach, describe, expect, it, vi } from "vitest";

import type { StreamEventDto } from "../../types";

const { layout, toggleTool } = vi.hoisted(() => ({
  layout: { visible: { streams: false } },
  toggleTool: vi.fn(),
}));

vi.mock("../../layout", () => ({
  useLayout: {
    getState: () => ({ visible: layout.visible, toggleTool }),
  },
}));

import { createStreamSlice } from "./streams";

function harness() {
  const state: Record<string, unknown> = {};
  const set = (patch: Record<string, unknown>) => Object.assign(state, patch);
  const get = () => state as never;
  const slice = createStreamSlice(set as never, get as never, {} as never);
  Object.assign(state, slice);
  return { state: state as Record<string, any>, slice };
}

function opened(id = 1): StreamEventDto {
  return {
    type: "opened",
    id,
    kind: "sse",
    name: "events",
    method: "GET",
    url: "http://x/events",
    at: 1,
  };
}

function message(id = 1, text = "hello"): StreamEventDto {
  return { type: "message", id, direction: "incoming", text, at: 2 };
}

beforeEach(() => {
  layout.visible.streams = false;
  toggleTool.mockReset();
});

describe("stream slice", () => {
  it("adds an opened session, focuses it and reveals a hidden panel", () => {
    const { state, slice } = harness();

    slice.applyStreamEvent(opened());

    expect(state.streamSessions).toHaveLength(1);
    expect(state.streamSessions[0]).toMatchObject({ id: 1, kind: "sse", state: "open" });
    expect(state.activeStreamId).toBe(1);
    expect(toggleTool).toHaveBeenCalledWith("streams");
  });

  it("does not duplicate an already-open session", () => {
    const { state, slice } = harness();
    slice.applyStreamEvent(opened());

    slice.applyStreamEvent(opened());

    expect(state.streamSessions).toHaveLength(1);
  });

  it("counts a message as unread while the panel is hidden", () => {
    const { state, slice } = harness();
    slice.applyStreamEvent(opened());
    layout.visible.streams = false;

    slice.applyStreamEvent(message());

    expect(state.streamSessions[0].messages).toHaveLength(1);
    expect(state.streamUnread).toBe(true);
  });

  it("does not flag messages read while the panel is visible", () => {
    const { state, slice } = harness();
    slice.applyStreamEvent(opened());
    layout.visible.streams = true;

    slice.applyStreamEvent(message());

    expect(state.streamUnread).toBe(false);
  });

  it("records an error and keeps it through a later close", () => {
    const { state, slice } = harness();
    slice.applyStreamEvent(opened());

    slice.applyStreamEvent({ type: "error", id: 1, message: "boom", at: 3 });
    expect(state.streamSessions[0]).toMatchObject({ state: "error", error: "boom" });

    slice.applyStreamEvent({ type: "closed", id: 1, at: 4 });
    expect(state.streamSessions[0].state).toBe("error");
  });

  it("marks a stream closed only when it is open", () => {
    const { state, slice } = harness();
    slice.applyStreamEvent(opened());
    slice.markStreamClosed(1);
    expect(state.streamSessions[0].state).toBe("closed");

    slice.applyStreamEvent({ type: "error", id: 1, message: "x", at: 2 });
    slice.markStreamClosed(1);
    expect(state.streamSessions[0].state).toBe("error");
  });

  it("selects a stream, clears unread and clears the list", () => {
    const { state, slice } = harness();
    slice.applyStreamEvent(opened());
    layout.visible.streams = false;
    slice.applyStreamEvent(message());
    expect(state.streamUnread).toBe(true);

    slice.selectStream(1);
    expect(state.activeStreamId).toBe(1);
    expect(state.streamUnread).toBe(false);

    slice.clearStreams();
    expect(state.streamSessions).toEqual([]);
    expect(state.activeStreamId).toBeNull();
  });

  it("only clears the read flag when it is set", () => {
    const { state, slice } = harness();
    state.streamUnread = false;
    slice.markStreamsRead();
    expect(state.streamUnread).toBe(false);
  });
});
