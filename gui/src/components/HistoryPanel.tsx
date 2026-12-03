import { Menu } from "@mantine/core";
import { IconX } from "@tabler/icons-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { useVirtualizer } from "@tanstack/react-virtual";
import { useStore } from "../store";
import type { HistoryEntry } from "../types";
import { LIST_OVERSCAN, virtualRowStyle } from "../virtualList";
import { RequestActionItems } from "./RequestActions";

/** Below this many rows the plain list renders; virtualizing tiny lists
 *  only adds wrappers without saving layout work. */
const VIRTUALIZE_AFTER = 60;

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
function HistoryRow({ entry, selected }: { entry: HistoryEntry; selected: boolean }) {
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

/** One renderable line: a file group header or a history entry. */
type HistoryRowItem =
  { kind: "header"; path: string; fileName: string } | { kind: "entry"; entry: HistoryEntry };

/** Flatten grouped history into the row sequence the virtualizer counts. */
function flattenHistory(groups: HistoryGroup[]): HistoryRowItem[] {
  const rows: HistoryRowItem[] = [];
  for (const group of groups) {
    rows.push({ kind: "header", path: group.path, fileName: group.fileName });
    for (const entry of group.items) rows.push({ kind: "entry", entry });
  }
  return rows;
}

function HistoryRowItemView({
  row,
  selectedId,
}: {
  row: HistoryRowItem;
  selectedId: string | null;
}) {
  if (row.kind === "header") {
    return (
      <div className="panel-label history-group" title={row.path}>
        {row.fileName}
      </div>
    );
  }
  return <HistoryRow entry={row.entry} selected={row.entry.id === selectedId} />;
}

/**
 * Global request-history list — the selection source for the Request
 * and Response panels. Deleting a row only drops the record; the
 * source `.http` file is never touched (and rows never open files, so
 * a stale path after a rename is harmless).
 *
 * Long histories render only the visible rows (group headers + entries
 * are one flat row sequence); short ones keep the plain markup.
 */
export function HistoryPanel() {
  const { t } = useTranslation();
  const history = useStore((s) => s.history);
  const selectedId = useStore((s) => s.selectedHistoryId);
  const groups = useMemo(() => groupHistory(history), [history]);
  const rows = useMemo(() => flattenHistory(groups), [groups]);
  const virtual = rows.length > VIRTUALIZE_AFTER;
  const scrollRef = useRef<HTMLDivElement | null>(null);

  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => scrollRef.current,
    estimateSize: (index) => (rows[index]?.kind === "header" ? 26 : 54),
    overscan: LIST_OVERSCAN,
    getItemKey: (index) => {
      const row = rows[index];
      return row.kind === "header" ? `h:${row.path}` : row.entry.id;
    },
  });

  // Keep the selected entry visible after keyboard/programmatic selection.
  useEffect(() => {
    if (!virtual || !selectedId) return;
    const index = rows.findIndex((row) => row.kind === "entry" && row.entry.id === selectedId);
    if (index >= 0) virtualizer.scrollToIndex(index, { align: "auto" });
  }, [selectedId, rows, virtual, virtualizer]);

  return (
    <aside className="request-rail history-panel" ref={scrollRef}>
      {history.length === 0 && <div className="rail-empty">{t("history.empty")}</div>}
      {history.length > 0 && !virtual && (
        <>
          {groups.map((group) => (
            <div key={group.path}>
              <div className="panel-label history-group" title={group.path}>
                {group.fileName}
              </div>
              {group.items.map((entry) => (
                <HistoryRow key={entry.id} entry={entry} selected={entry.id === selectedId} />
              ))}
            </div>
          ))}
        </>
      )}
      {virtual && (
        <div
          className="history-virtual"
          style={{ height: virtualizer.getTotalSize(), position: "relative" }}
        >
          {virtualizer.getVirtualItems().map((item) => (
            <div
              key={item.key}
              data-index={item.index}
              ref={virtualizer.measureElement}
              style={virtualRowStyle(item)}
            >
              <HistoryRowItemView row={rows[item.index]} selectedId={selectedId} />
            </div>
          ))}
        </div>
      )}
    </aside>
  );
}
