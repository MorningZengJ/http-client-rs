import { IconX } from "@tabler/icons-react";
import { useStore } from "../store";
import type { HistoryEntry } from "../types";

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
 * Global request-history list — the selection source for the Request
 * and Response panels. Deleting a row only drops the record; the
 * source `.http` file is never touched (and rows never open files, so
 * a stale path after a rename is harmless).
 */
export function HistoryPanel() {
  const history = useStore((s) => s.history);
  const selectedId = useStore((s) => s.selectedHistoryId);
  const selectHistory = useStore((s) => s.selectHistory);
  const deleteHistory = useStore((s) => s.deleteHistory);
  const groups = groupHistory(history);

  return (
    <aside className="request-rail history-panel">
      {history.length === 0 && (
        <div className="rail-empty">
          No request history yet. Run a request and it shows up here.
        </div>
      )}
      {groups.map((group) => (
        <div key={group.path}>
          <div className="panel-label history-group" title={group.path}>
            {group.fileName}
          </div>
          {group.items.map((entry) => {
            const request = entry.result.request;
            const title = request.name ?? request.url;
            const sub = [
              request.name ? request.url : null,
              new Date(entry.ranAt).toLocaleTimeString(),
            ]
              .filter(Boolean)
              .join(" · ");
            return (
              // div, not button: the nested delete control would make a
              // button-in-button (mirrors WorkspaceTree's row pattern).
              <div
                key={entry.id}
                className={`request-row history-row method-${request.method}${
                  entry.id === selectedId ? " selected" : ""
                }`}
                role="button"
                tabIndex={0}
                onClick={() => selectHistory(entry.id)}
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
                  title="Remove from history"
                  onClick={(ev) => {
                    ev.stopPropagation();
                    deleteHistory(entry.id);
                  }}
                >
                  <IconX size={14} />
                </button>
              </div>
            );
          })}
        </div>
      ))}
    </aside>
  );
}
