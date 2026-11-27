import { Menu } from "@mantine/core";
import { IconX } from "@tabler/icons-react";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { useStore } from "../store";
import type { HistoryEntry } from "../types";
import { RequestActionItems } from "./RequestActions";

interface HistoryGroup {
  path: string;
  fileName: string;
  items: HistoryEntry[];
}

/**
 * Group the (already ranAt-desc) list by source file: the first sighting
 * of a path carries that file's newest entry, so group order follows
 * most-recent-file first and items stay newest-first within a group.
 */
function groupHistory(history: HistoryEntry[]): HistoryGroup[] {
  const indexOf = new Map<string, number>();
  const groups: HistoryGroup[] = [];
  for (const entry of history) {
    let index = indexOf.get(entry.path);
    if (index === undefined) {
      index = groups.length;
      indexOf.set(entry.path, index);
      groups.push({ path: entry.path, fileName: entry.fileName, items: [] });
    }
    groups[index].items.push(entry);
  }
  return groups;
}

/**
 * One history row: click selects (feeding the Exchange panel), right
 * click also selects and opens the shared action menu (jump / rerun /
 * copy). Per-row state so several menus can coexist.
 */
function HistoryRow({
  entry,
  selected,
}: {
  entry: HistoryEntry;
  selected: boolean;
}) {
  const { t, i18n } = useTranslation();
  const selectHistory = useStore((s) => s.selectHistory);
  const deleteHistory = useStore((s) => s.deleteHistory);
  const [menuOpen, setMenuOpen] = useState(false);
  const request = entry.result.request;
  const title = request.name ?? request.url;
  const sub = [
    request.name ? request.url : null,
    new Date(entry.ranAt).toLocaleTimeString(i18n.language),
  ]
    .filter(Boolean)
    .join(" · ");

  return (
    <Menu
      opened={menuOpen}
      // Controlled: only the context menu opens it — a left click must
      // just select the row (ignore onChange(true) from the target).
      onChange={(open) => {
        if (!open) setMenuOpen(false);
      }}
      position="right-start"
      shadow="md"
      classNames={{
        dropdown: "tool-menu",
        item: "tool-menu-item",
        label: "tool-menu-label",
        divider: "tool-menu-divider",
      }}
    >
      <Menu.Target>
        {/* div, not button: the nested delete control would make a
            button-in-button (mirrors WorkspaceTree's row pattern). */}
        <div
          className={`request-row history-row method-${request.method}${
            selected ? " selected" : ""
          }`}
          role="button"
          tabIndex={0}
          onClick={() => selectHistory(entry.id)}
          onContextMenu={(ev) => {
            ev.preventDefault();
            ev.stopPropagation();
            // Right-clicking the delete button keeps its own affordance.
            if ((ev.target as HTMLElement).closest(".hist-remove")) return;
            selectHistory(entry.id);
            setMenuOpen(true);
          }}
          onKeyDown={(ev) => {
            if (ev.key === "Enter" || ev.key === " ") {
              ev.preventDefault();
              selectHistory(entry.id);
            }
          }}
        >
          <span className="method-rule" aria-hidden />
          <span className="verb">{request.method}</span>
          <span className="req-name">
            <span className="title" title={title}>
              {title}
            </span>
            <span className="sub" title={request.url}>
              {sub}
            </span>
          </span>
          <button
            type="button"
            className="hist-remove"
            title={t("history.remove")}
            onClick={(ev) => {
              ev.stopPropagation();
              deleteHistory(entry.id);
            }}
          >
            <IconX size={14} />
          </button>
        </div>
      </Menu.Target>
      <Menu.Dropdown>
        <RequestActionItems entry={entry} />
      </Menu.Dropdown>
    </Menu>
  );
}

/**
 * Global request-history list — the selection source for the Request
 * and Response panels. Deleting a row only drops the record; the
 * source `.http` file is never touched (and rows never open files, so
 * a stale path after a rename is harmless).
 */
export function HistoryPanel() {
  const { t } = useTranslation();
  const history = useStore((s) => s.history);
  const selectedId = useStore((s) => s.selectedHistoryId);
  const groups = groupHistory(history);

  return (
    <aside className="request-rail history-panel">
      {history.length === 0 && (
        <div className="rail-empty">{t("history.empty")}</div>
      )}
      {groups.map((group) => (
        <div key={group.path}>
          <div className="panel-label history-group" title={group.path}>
            {group.fileName}
          </div>
          {group.items.map((entry) => (
            <HistoryRow
              key={entry.id}
              entry={entry}
              selected={entry.id === selectedId}
            />
          ))}
        </div>
      ))}
    </aside>
  );
}
