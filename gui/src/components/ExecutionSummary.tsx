import { Menu } from "@mantine/core";
import {
  IconCheck,
  IconCopy,
  IconDotsVertical,
  IconExternalLink,
  IconPlayerPlay,
} from "@tabler/icons-react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { useStore } from "../store";
import { formatBytes, formatClock, formatElapsed, statusClass, tryPrettyJson } from "../format";
import { decodeBody } from "../bytes";
import { copyText } from "../clipboard";
import { useCopyFeedback } from "./ExchangeParts";
import { RequestActionItems } from "./RequestActions";
import type { HistoryEntry } from "../types";

/** Open the request URL in the system browser (mock mode → new tab). */
async function openInBrowser(url: string): Promise<void> {
  try {
    await openUrl(url);
  } catch {
    window.open(url, "_blank", "noopener");
  }
}

function separator() {
  return (
    <span className="sum-sep" aria-hidden="true">
      ·
    </span>
  );
}

/**
 * One-line execution summary under the Exchange title bar: status
 * badge, timing, size, header count, wall clock, plus copy/open/more
 * actions. Follows the selected history entry like both inspectors.
 */
export function ExecutionSummary({ entry }: { entry: HistoryEntry | null }) {
  const running = useStore((s) => s.running);
  const { copiedKey, copy } = useCopyFeedback();

  if (!entry) {
    return (
      <div className="exec-summary" aria-label="执行摘要">
        <span className="sum-status sum-idle">
          {running ? "···" : "—"}
        </span>
        <span className="sum-metric muted">
          {running ? "Sending request…" : "选择历史记录以查看执行摘要"}
        </span>
      </div>
    );
  }

  const { request, response } = entry.result;
  const bodyText = tryPrettyJson(decodeBody(response.body)).pretty;

  return (
    <div className="exec-summary" aria-label="执行摘要">
      <button
        type="button"
        className="sec-btn run"
        title="再次运行"
        aria-label="再次运行"
        disabled={running}
        onClick={() => void useStore.getState().rerunHistory(entry.id)}
      >
        <IconPlayerPlay size={14} />
      </button>
      <span className={`sum-status ${statusClass(response.status)}`}>
        {response.status} {response.reason}
      </span>
      <span className="sum-metric">{formatElapsed(response.elapsed)}</span>
      {separator()}
      <span className="sum-metric">{formatBytes(response.body.length)}</span>
      {separator()}
      <span className="sum-metric">{response.headers.length} Headers</span>
      {separator()}
      <span
        className="sum-metric sum-clock"
        title={new Date(entry.ranAt).toLocaleString()}
      >
        {formatClock(entry.ranAt)}
      </span>

      <span className="toolbar-spacer" />

      <button
        type="button"
        className={copiedKey === "sum-body" ? "sec-btn copied" : "sec-btn"}
        title={copiedKey === "sum-body" ? "已复制" : "复制响应正文"}
        aria-label="复制响应正文"
        onClick={() => void copy(bodyText, "sum-body")}
      >
        {copiedKey === "sum-body" ? (
          <IconCheck size={14} />
        ) : (
          <IconCopy size={14} />
        )}
      </button>
      <button
        type="button"
        className="sec-btn"
        title="在浏览器中打开请求 URL"
        aria-label="在浏览器中打开"
        onClick={() => void openInBrowser(request.url)}
      >
        <IconExternalLink size={14} />
      </button>
      <Menu
        position="bottom-end"
        shadow="md"
        classNames={{
          dropdown: "tool-menu",
          item: "tool-menu-item",
          label: "tool-menu-label",
          divider: "tool-menu-divider",
        }}
      >
        <Menu.Target>
          <button
            type="button"
            className="sec-btn"
            title="更多操作"
            aria-label="更多操作"
          >
            <IconDotsVertical size={14} />
          </button>
        </Menu.Target>
        <Menu.Dropdown>
          <RequestActionItems entry={entry} />
          <Menu.Divider />
          <Menu.Label>复制</Menu.Label>
          <Menu.Item
            leftSection={<IconCopy size={14} />}
            onClick={() => void copyText(bodyText)}
          >
            响应正文
          </Menu.Item>
          <Menu.Item
            leftSection={<IconCopy size={14} />}
            onClick={() =>
              void copyText(
                response.headers.map(([k, v]) => `${k}: ${v}`).join("\n"),
              )
            }
          >
            响应 Headers
          </Menu.Item>
          <Menu.Item
            leftSection={<IconCopy size={14} />}
            onClick={() =>
              void copyText(
                request.headers.map(([k, v]) => `${k}: ${v}`).join("\n"),
              )
            }
          >
            请求 Headers
          </Menu.Item>
        </Menu.Dropdown>
      </Menu>
    </div>
  );
}
