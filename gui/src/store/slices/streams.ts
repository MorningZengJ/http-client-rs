import type { StateCreator } from "zustand";

import { useLayout } from "../../layout";
import { reduceStreamEvent, type StreamSession } from "../../streamPayload";
import type { StreamEventDto } from "../../types";
import type { AppState } from "../types";

export interface StreamSlice {
  /** Live/recent stream connections, oldest first. In-memory only. */
  streamSessions: StreamSession[];
  activeStreamId: number | null;
  /** A stream event arrived while the panel was hidden. */
  streamUnread: boolean;
  /** Apply one `stream-event` from the Tauri backend. */
  applyStreamEvent: (event: StreamEventDto) => void;
  selectStream: (id: number | null) => void;
  /** Optimistically mark a session closed after `stream_close`. */
  markStreamClosed: (id: number) => void;
  /** Forget every session (the panel's clear button). */
  clearStreams: () => void;
  markStreamsRead: () => void;
}

/** Live-stream state and actions. Leaf slice: layout visibility is read
 *  from the layout store, never from another slice's internals. */
export const createStreamSlice: StateCreator<AppState, [], [], StreamSlice> = (set, get) => ({
  streamSessions: [],
  activeStreamId: null,
  streamUnread: false,

  applyStreamEvent(event) {
    const sessions = reduceStreamEvent(get().streamSessions, event);
    let active = get().activeStreamId;
    if (event.type === "opened") {
      active = event.id;
      const layout = useLayout.getState();
      // A connection opening is a user action with live feedback; reveal
      // the panel once (a later manual hide is respected until the next
      // connection opens).
      if (!layout.visible.streams) layout.toggleTool("streams");
    }
    if (active != null && !sessions.some((session) => session.id === active)) {
      active = sessions[sessions.length - 1]?.id ?? null;
    }
    const visible = useLayout.getState().visible.streams;
    const unread = event.type === "opened" ? get().streamUnread : get().streamUnread || !visible;
    set({ streamSessions: sessions, activeStreamId: active, streamUnread: unread });
  },

  selectStream(id) {
    set({ activeStreamId: id, streamUnread: false });
  },

  markStreamClosed(id) {
    set({
      streamSessions: get().streamSessions.map((session) =>
        session.id === id && session.state === "open"
          ? { ...session, state: "closed" as const }
          : session,
      ),
    });
  },

  clearStreams() {
    set({ streamSessions: [], activeStreamId: null, streamUnread: false });
  },

  markStreamsRead() {
    if (!get().streamUnread) return;
    set({ streamUnread: false });
  },
});
