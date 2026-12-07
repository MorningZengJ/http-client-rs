import { describe, expect, it } from "vitest";
import {
  MAX_STREAM_MESSAGES,
  MAX_STREAM_MESSAGE_CHARS,
  MAX_STREAM_SESSIONS,
  reduceStreamEvent,
  type StreamSession,
} from "./streamPayload";
import type { StreamEventDto, StreamKind } from "./types";

function opened(id: number, kind: StreamKind = "sse"): StreamEventDto {
  return {
    type: "opened",
    id,
    kind,
    name: null,
    method: "GET",
    url: `http://target.test/${id}`,
    at: id,
  };
}

function message(id: number, text = "hello", at = 10): StreamEventDto {
  return { type: "message", id, direction: "incoming", text, at };
}

describe("reduceStreamEvent", () => {
  it("adds an opened session and ignores a duplicate open", () => {
    const once = reduceStreamEvent([], opened(1));
    expect(once).toHaveLength(1);
    expect(once[0]).toMatchObject({
      id: 1,
      kind: "sse",
      state: "open",
      error: null,
      startedAt: 1,
      messages: [],
    });
    expect(reduceStreamEvent(once, opened(1))).toBe(once);
  });

  it("appends messages with increasing per-session sequence numbers", () => {
    const sessions = reduceStreamEvent(reduceStreamEvent([], opened(1)), message(1, "one"));
    const next = reduceStreamEvent(sessions, {
      type: "message",
      id: 1,
      direction: "outgoing",
      text: "two",
      at: 12,
    });
    expect(next[0].messages).toEqual([
      { seq: 1, direction: "incoming", text: "one", at: 10 },
      { seq: 2, direction: "outgoing", text: "two", at: 12 },
    ]);
  });

  it("ignores events for an unknown stream", () => {
    const current = reduceStreamEvent([], opened(1));
    expect(reduceStreamEvent(current, message(2))).toBe(current);
    expect(reduceStreamEvent(current, { type: "closed", id: 2, at: 1 })).toBe(current);
    expect(reduceStreamEvent(current, { type: "error", id: 2, message: "x", at: 1 })).toBe(current);
  });

  it("marks error and keeps it after a closed event", () => {
    let sessions = reduceStreamEvent([], opened(1));
    sessions = reduceStreamEvent(sessions, { type: "error", id: 1, message: "boom", at: 2 });
    expect(sessions[0].state).toBe("error");
    expect(sessions[0].error).toBe("boom");
    sessions = reduceStreamEvent(sessions, { type: "closed", id: 1, at: 3 });
    expect(sessions[0].state).toBe("error");
    expect(sessions[0].error).toBe("boom");
  });

  it("marks a clean close", () => {
    const sessions = reduceStreamEvent(reduceStreamEvent([], opened(1)), {
      type: "closed",
      id: 1,
      at: 2,
    });
    expect(sessions[0].state).toBe("closed");
    expect(sessions[0].error).toBeNull();
  });

  it("caps messages per session and keeps the newest sequence numbers", () => {
    let sessions = reduceStreamEvent([], opened(1));
    for (let index = 0; index < MAX_STREAM_MESSAGES + 3; index += 1) {
      sessions = reduceStreamEvent(sessions, message(1, `m${index}`));
    }
    expect(sessions[0].messages).toHaveLength(MAX_STREAM_MESSAGES);
    expect(sessions[0].messages[0].seq).toBe(4);
    expect(sessions[0].messages[sessions[0].messages.length - 1].text).toBe(
      `m${MAX_STREAM_MESSAGES + 2}`,
    );
  });

  it("truncates oversized messages", () => {
    const sessions = reduceStreamEvent(
      reduceStreamEvent([], opened(1)),
      message(1, "x".repeat(MAX_STREAM_MESSAGE_CHARS + 5)),
    );
    expect(sessions[0].messages[0].text).toHaveLength(MAX_STREAM_MESSAGE_CHARS + 14);
    expect(sessions[0].messages[0].text.endsWith("… (truncated)")).toBe(true);
  });

  it("drops the oldest ended session when the session cap is exceeded", () => {
    let sessions: StreamSession[] = [];
    for (let id = 1; id <= MAX_STREAM_SESSIONS; id += 1) {
      sessions = reduceStreamEvent(sessions, opened(id));
    }
    sessions = reduceStreamEvent(sessions, { type: "closed", id: 1, at: 2 });
    sessions = reduceStreamEvent(sessions, opened(MAX_STREAM_SESSIONS + 1));
    expect(sessions).toHaveLength(MAX_STREAM_SESSIONS);
    expect(sessions.some((session) => session.id === 1)).toBe(false);
    expect(sessions.some((session) => session.id === MAX_STREAM_SESSIONS + 1)).toBe(true);
  });
});
