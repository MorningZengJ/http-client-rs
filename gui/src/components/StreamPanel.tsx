import {
  useEffect,
  useRef,
  useState,
  type KeyboardEvent,
  type ReactElement,
  type UIEvent,
} from "react";
import {
  IconArrowDownLeft,
  IconArrowUpRight,
  IconPlugConnectedX,
  IconSend,
  IconTrash,
} from "@tabler/icons-react";
import { useTranslation } from "react-i18next";
import { api } from "../api";
import { useStore } from "../store";
import type { StreamSession } from "../streamPayload";
import type { StreamKind } from "../types";
import { Hint } from "./Hint";

/** Scroll positions closer than this to the bottom count as "pinned". */
const PINNED_THRESHOLD = 48;

const STATE_KEY = {
  open: "streams.open",
  closed: "streams.closed",
  error: "streams.error",
} as const;

const KIND_KEY = {
  sse: "streams.kind.sse",
  ndjson: "streams.kind.ndjson",
  websocket: "streams.kind.websocket",
  graphql: "streams.kind.graphql",
} as const satisfies Record<StreamKind, string>;

/**
 * Stream tool window: one tab per SSE/NDJSON/WebSocket/GraphQL
 * connection, its live message log, and a composer for writing to an
 * open WebSocket. The backend owns the connection; this panel only
 * renders `stream-event` payloads and calls `stream_send` / `stream_close`.
 */
export function StreamPanel(): ReactElement {
  const { t } = useTranslation();
  const sessions = useStore((s) => s.streamSessions);
  const activeId = useStore((s) => s.activeStreamId);
  const selectStream = useStore((s) => s.selectStream);
  const markStreamClosed = useStore((s) => s.markStreamClosed);
  const clearStreams = useStore((s) => s.clearStreams);
  const markStreamsRead = useStore((s) => s.markStreamsRead);
  const [draft, setDraft] = useState("");
  const [sending, setSending] = useState(false);
  const [sendError, setSendError] = useState<string | null>(null);
  const scrollRef = useRef<HTMLDivElement | null>(null);
  const pinned = useRef(true);

  const active =
    sessions.find((session) => session.id === activeId) ?? sessions[sessions.length - 1] ?? null;
  const canSend =
    active !== null &&
    active.state === "open" &&
    (active.kind === "websocket" || active.kind === "graphql");

  // Rendering the panel is the read that clears the stripe dot.
  useEffect(() => {
    markStreamsRead();
  }, [markStreamsRead, sessions.length, active?.id]);

  useEffect(() => {
    setSendError(null);
    pinned.current = true;
  }, [active?.id]);

  // Follow new messages while the user is at the bottom.
  useEffect(() => {
    if (!pinned.current) return;
    const element = scrollRef.current;
    if (element) element.scrollTop = element.scrollHeight;
  }, [active?.id, active?.messages.length]);

  const onScroll = (event: UIEvent<HTMLDivElement>) => {
    const element = event.currentTarget;
    pinned.current =
      element.scrollHeight - element.scrollTop - element.clientHeight < PINNED_THRESHOLD;
  };

  const closeActive = async () => {
    if (!active || active.state !== "open") return;
    try {
      await api.streamClose(active.id);
    } catch {
      // The server may have closed it first; the local state is what
      // matters for the panel.
    }
    markStreamClosed(active.id);
  };

  const clearAll = async () => {
    const open = sessions.filter((session) => session.state === "open");
    await Promise.all(open.map((session) => api.streamClose(session.id).catch(() => undefined)));
    clearStreams();
  };

  const send = async () => {
    if (!active || !canSend || draft.length === 0) return;
    setSending(true);
    setSendError(null);
    try {
      await api.streamSend(active.id, draft);
      setDraft("");
    } catch (error) {
      setSendError(String(error));
    } finally {
      setSending(false);
    }
  };

  const onComposerKey = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) {
      event.preventDefault();
      void send();
    }
  };

  return (
    <div className="stream-panel">
      <div className="panel-label-row">
        <div className="panel-actions">
          <Hint label={t("streams.closeConnection")}>
            <button
              type="button"
              className="panel-btn"
              aria-label={t("streams.closeConnection")}
              disabled={!active || active.state !== "open"}
              onClick={() => void closeActive()}
            >
              <IconPlugConnectedX size={16} />
            </button>
          </Hint>
          <Hint label={t("streams.clearAll")}>
            <button
              type="button"
              className="panel-btn"
              aria-label={t("streams.clearAll")}
              disabled={sessions.length === 0}
              onClick={() => void clearAll()}
            >
              <IconTrash size={16} />
            </button>
          </Hint>
        </div>
      </div>

      {sessions.length === 0 ? (
        <div className="resp-empty">{t("streams.empty")}</div>
      ) : (
        <>
          <div className="stream-sessions" role="tablist">
            {sessions.map((session) => (
              <button
                key={session.id}
                type="button"
                role="tab"
                aria-selected={active?.id === session.id}
                className={active?.id === session.id ? "stream-session active" : "stream-session"}
                title={session.url}
                onClick={() => selectStream(session.id)}
              >
                <span className={`stream-dot ${session.state}`} aria-hidden />
                <span className="stream-session-label">{sessionLabel(session)}</span>
                <span className="stream-session-kind">{t(KIND_KEY[session.kind])}</span>
              </button>
            ))}
          </div>

          {active && (
            <div className="stream-detail">
              <div className="stream-head">
                <span className={`stream-state ${active.state}`}>{t(STATE_KEY[active.state])}</span>
                <span className="stream-head-method">{active.method}</span>
                <span className="stream-head-url" title={active.url}>
                  {active.url}
                </span>
                <span className="script-meta">
                  {t("streams.messages", { count: active.messages.length })}
                </span>
              </div>
              {active.error && <div className="stream-error">{active.error}</div>}
              <div className="stream-messages" ref={scrollRef} onScroll={onScroll}>
                {active.messages.length === 0 ? (
                  <div className="resp-empty">{t("streams.noMessages")}</div>
                ) : (
                  active.messages.map((message) => (
                    <div className={`stream-msg stream-msg-${message.direction}`} key={message.seq}>
                      <span className="stream-msg-time">
                        {new Date(message.at).toLocaleTimeString()}
                      </span>
                      <span
                        className="stream-msg-dir"
                        title={
                          message.direction === "incoming"
                            ? t("streams.incoming")
                            : t("streams.outgoing")
                        }
                      >
                        {message.direction === "incoming" ? (
                          <IconArrowDownLeft size={12} />
                        ) : (
                          <IconArrowUpRight size={12} />
                        )}
                      </span>
                      <span className="stream-msg-text">
                        {message.text === "" ? t("streams.emptyMessage") : message.text}
                      </span>
                    </div>
                  ))
                )}
              </div>
              {canSend && (
                <div className="stream-composer">
                  <textarea
                    className="stream-composer-input"
                    rows={2}
                    value={draft}
                    placeholder={t("streams.sendPlaceholder")}
                    onChange={(event) => setDraft(event.target.value)}
                    onKeyDown={onComposerKey}
                  />
                  <Hint label={t("streams.send")}>
                    <button
                      type="button"
                      className="panel-btn stream-send-btn"
                      aria-label={t("streams.send")}
                      disabled={sending || draft.length === 0}
                      onClick={() => void send()}
                    >
                      <IconSend size={14} />
                    </button>
                  </Hint>
                </div>
              )}
              {sendError && <div className="stream-send-error">{sendError}</div>}
            </div>
          )}
        </>
      )}
    </div>
  );
}

function sessionLabel(session: StreamSession): string {
  return session.name ?? `${session.method} ${session.url}`;
}
