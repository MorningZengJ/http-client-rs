import { useId, useLayoutEffect, type ReactElement } from "react";
import { useTranslation } from "react-i18next";
import {
  IconAlertTriangle,
  IconChevronDown,
  IconChevronRight,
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
  const { t } = useTranslation();
  const dismiss = useNotifications((s) => s.dismiss);
  const toggleExpanded = useNotifications((s) => s.toggleExpanded);
  const detailId = useId();
  const hasDetail = entry.detail != null;
  return (
    // div, not button: the nested dismiss control would make a
    // button-in-button (mirrors HistoryPanel/WorkspaceTree row pattern).
    <div
      className={`notify-row level-${entry.level}${entry.read ? "" : " unread"}${
        entry.expanded ? " expanded" : ""
      }`}
      role="listitem"
    >
      <span className="notify-rail" aria-hidden />
      <span className="notify-icon" aria-hidden>
        {LEVEL_ICON[entry.level]}
      </span>
      <span className="notify-body">
        <span className="notify-title">{entry.title}</span>
        {hasDetail && (
          <span className="notify-detail" title={entry.detail}>
            {entry.detail}
          </span>
        )}
      </span>
      {entry.source != null && (
        <span className="notify-source">{entry.source}</span>
      )}
      <span className="notify-time">{formatClock(entry.at)}</span>
      {!entry.read && (
        <span className="notify-dot" aria-label={t("common.unread")} />
      )}
      {hasDetail && (
        <button
          type="button"
          className="notify-expand"
          aria-expanded={entry.expanded}
          aria-controls={detailId}
          aria-label={
            entry.expanded
              ? t("notifications.collapseDetails")
              : t("notifications.expandDetails")
          }
          title={
            entry.expanded
              ? t("notifications.collapseDetails")
              : t("notifications.expandDetails")
          }
          onClick={(e) => {
            e.stopPropagation();
            toggleExpanded(entry.id);
          }}
        >
          {entry.expanded ? (
            <IconChevronDown size={12} />
          ) : (
            <IconChevronRight size={12} />
          )}
        </button>
      )}
      <button
        type="button"
        className="notify-remove"
        title={t("common.dismiss")}
        onClick={(e) => {
          e.stopPropagation();
          dismiss(entry.id);
        }}
      >
        <IconX size={12} />
      </button>
      {hasDetail && (
        <div
          className="notify-full-detail"
          id={detailId}
          hidden={!entry.expanded}
        >
          {entry.detail}
        </div>
      )}
    </div>
  );
}

/**
 * Event-log tool window: flat newest-first timeline of notify() entries
 * (failures and warnings only — completed runs are not recorded).
 * Mounts only while visible (renderZone filters on visible), so the
 * mount effect can blanket-mark everything read — anything arriving
 * while open was already created read by notify() itself. The panel
 * therefore never shows unread rows (that state lives on the stripe
 * badge while the panel is hidden). Rows with a detail expose a
 * chevron for the full multi-line text.
 */
export function NotificationsPanel() {
  const { t } = useTranslation();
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
            title={t("common.clearAll")}
            disabled={entries.length === 0}
            onClick={() => clearAll()}
          >
            <IconTrash size={16} />
          </button>
        </div>
      </div>
      {entries.length === 0 ? (
        <div className="rail-empty">{t("notifications.empty")}</div>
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
