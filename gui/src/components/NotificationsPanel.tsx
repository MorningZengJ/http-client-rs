import { useLayoutEffect, type ReactElement } from "react";
import {
  IconAlertTriangle,
  IconCircleCheck,
  IconCircleX,
  IconInfoCircle,
  IconTrash,
  IconX,
} from "@tabler/icons-react";
import { formatClock } from "../format";
import {
  useNotifications,
  type NotifyLevel,
  type NotificationEntry,
} from "../notifications";

/** Level → icon (colors come from the `level-*` CSS tokens). */
const LEVEL_ICON: Record<NotifyLevel, ReactElement> = {
  info: <IconInfoCircle size={14} strokeWidth={1.75} />,
  success: <IconCircleCheck size={14} strokeWidth={1.75} />,
  warning: <IconAlertTriangle size={14} strokeWidth={1.75} />,
  error: <IconCircleX size={14} strokeWidth={1.75} />,
};

function NotificationRow({ entry }: { entry: NotificationEntry }) {
  const dismiss = useNotifications((s) => s.dismiss);
  return (
    // div, not button: the nested dismiss control would make a
    // button-in-button (mirrors HistoryPanel/WorkspaceTree row pattern).
    <div
      className={`notify-row level-${entry.level}${entry.read ? "" : " unread"}`}
      role="listitem"
    >
      <span className="notify-rail" aria-hidden />
      <span className="notify-icon" aria-hidden>
        {LEVEL_ICON[entry.level]}
      </span>
      <span className="notify-body">
        <span className="notify-title">{entry.title}</span>
        {entry.detail != null && (
          <span className="notify-detail" title={entry.detail}>
            {entry.detail}
          </span>
        )}
      </span>
      {entry.source != null && (
        <span className="notify-source">{entry.source}</span>
      )}
      <span className="notify-time">{formatClock(entry.at)}</span>
      {!entry.read && <span className="notify-dot" aria-label="Unread" />}
      <button
        type="button"
        className="notify-remove"
        title="Dismiss"
        onClick={(e) => {
          e.stopPropagation();
          dismiss(entry.id);
        }}
      >
        <IconX size={12} />
      </button>
    </div>
  );
}

/**
 * Event-log tool window: flat newest-first timeline of notify() entries.
 * Mounts only while visible (renderZone filters on visible), so the
 * mount effect can blanket-mark everything read — anything arriving
 * while open was already created read by notify() itself. The panel
 * therefore never shows unread rows (that state lives on the stripe
 * badge while the panel is hidden).
 */
export function NotificationsPanel() {
  const entries = useNotifications((s) => s.entries);
  const markAllRead = useNotifications((s) => s.markAllRead);
  const clearAll = useNotifications((s) => s.clearAll);

  // Layout effect: mark read before paint so rows never flash their
  // unread styling for a frame on open.
  useLayoutEffect(() => {
    markAllRead();
  }, [markAllRead]);

  return (
    <aside className="request-rail notify-panel">
      <div className="panel-label-row">
        <div className="panel-actions">
          <button
            type="button"
            className="panel-btn"
            title="Clear all"
            disabled={entries.length === 0}
            onClick={() => clearAll()}
          >
            <IconTrash size={16} />
          </button>
        </div>
      </div>
      {entries.length === 0 ? (
        <div className="rail-empty">
          No notifications yet. Runs and saves show up here.
        </div>
      ) : (
        <div className="notify-list" role="log">
          {entries.map((entry) => (
            <NotificationRow key={entry.id} entry={entry} />
          ))}
        </div>
      )}
    </aside>
  );
}
