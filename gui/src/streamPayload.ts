/**
 * Live-stream panel state reducer.
 *
 * The Tauri backend emits one `stream-event` per opened connection,
 * message, error and close. This module turns that append-only feed into
 * the session/message lists the Stream tool window renders. Pure — no
 * React or store imports — so the capping and lifecycle rules are tested
 * in isolation.
 */
import type { StreamDirection, StreamEventDto, StreamKind } from "./types";

export interface StreamMessage {
  /** 1-based, increasing within one session (survives trimming). */
  seq: number;
  direction: StreamDirection;
  text: string;
  /** Epoch milliseconds. */
  at: number;
}

export interface StreamSession {
  id: number;
  kind: StreamKind;
  name: string | null;
  method: string;
  url: string;
  /** Epoch milliseconds of the open event. */
  startedAt: number;
  /** `error` is sticky: a close after a protocol error keeps the error. */
  state: "open" | "closed" | "error";
  error: string | null;
  messages: StreamMessage[];
}

/** Sessions kept in the panel; older ended sessions are dropped first. */
export const MAX_STREAM_SESSIONS = 20;
/** Messages kept per session; the backend already caps at 10k. */
export const MAX_STREAM_MESSAGES = 2000;
/** One message beyond this is truncated for display safety. */
export const MAX_STREAM_MESSAGE_CHARS = 100_000;

/** Apply one backend event, returning a fresh list. Unknown ids are
 *  ignored (a message can only follow its `opened`; the host guarantees
 *  that ordering). */
export function reduceStreamEvent(
  sessions: StreamSession[],
  event: StreamEventDto,
): StreamSession[] {
  switch (event.type) {
    case "opened": {
      if (sessions.some((session) => session.id === event.id)) return sessions;
      return capSessions([
        ...sessions,
        {
          id: event.id,
          kind: event.kind,
          name: event.name,
          method: event.method,
          url: event.url,
          startedAt: event.at,
          state: "open",
          error: null,
          messages: [],
        },
      ]);
    }
    case "message": {
      let matched = false;
      const next = sessions.map((session) => {
        if (session.id !== event.id) return session;
        matched = true;
        const previous = session.messages[session.messages.length - 1];
        const message: StreamMessage = {
          seq: (previous?.seq ?? 0) + 1,
          direction: event.direction,
          text: truncateMessage(event.text),
          at: event.at,
        };
        const messages = [...session.messages, message];
        return {
          ...session,
          messages:
            messages.length > MAX_STREAM_MESSAGES
              ? messages.slice(messages.length - MAX_STREAM_MESSAGES)
              : messages,
        };
      });
      return matched ? next : sessions;
    }
    case "error": {
      let matched = false;
      const next = sessions.map((session) => {
        if (session.id !== event.id) return session;
        matched = true;
        return { ...session, state: "error" as const, error: event.message };
      });
      return matched ? next : sessions;
    }
    case "closed": {
      let matched = false;
      const next = sessions.map((session) => {
        if (session.id !== event.id) return session;
        matched = true;
        if (session.state === "error") return session;
        return { ...session, state: "closed" as const };
      });
      return matched ? next : sessions;
    }
  }
}

function truncateMessage(text: string): string {
  if (text.length <= MAX_STREAM_MESSAGE_CHARS) return text;
  return `${text.slice(0, MAX_STREAM_MESSAGE_CHARS)}\n… (truncated)`;
}

/** Drop the oldest ended sessions first; only then the oldest open ones. */
function capSessions(sessions: StreamSession[]): StreamSession[] {
  if (sessions.length <= MAX_STREAM_SESSIONS) return sessions;
  const next = [...sessions];
  while (next.length > MAX_STREAM_SESSIONS) {
    const ended = next.findIndex((session) => session.state !== "open");
    next.splice(ended === -1 ? 0 : ended, 1);
  }
  return next;
}
