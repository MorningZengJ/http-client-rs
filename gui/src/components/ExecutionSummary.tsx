import { Menu } from "@mantine/core";
import {
  IconCheck,
  IconCopy,
  IconDotsVertical,
  IconExternalLink,
  IconPlayerPlay,
} from "@tabler/icons-react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { useTranslation } from "react-i18next";
import { useStore } from "../store";
import { formatBytes, formatClock, formatElapsed, statusClass } from "../format";
import { responseView } from "../responseView";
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
  const { t, i18n } = useTranslation();
  const running = useStore((s) => s.running);
  const { copiedKey, copy } = useCopyFeedback();

  if (!entry) {
    return (
      <div className="exec-summary" aria-label={t("exchange.summaryAria")}>
        <span className="sum-status sum-idle">{running ? "···" : "—"}</span>
        <span className="sum-metric muted">
          {running ? t("exchange.sending") : t("exchange.selectHistory")}
        </span>
      </div>
    );
  }

  const { request, response } = entry.result;
  const bodyText = responseView(response).pretty;
  const tests = entry.result.tests ?? [];
  const passedTests = tests.filter((test) => test.passed).length;

  return (
    <div className="exec-summary" aria-label={t("exchange.summaryAria")}>
      <button
        type="button"
        className="sec-btn run"
        title={t("common.runAgain")}
        aria-label={t("common.runAgain")}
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
      <span className="sum-metric">
        {t("exchange.headersCount", { count: response.headers.length })}
      </span>
      {tests.length > 0 && (
        <>
          {separator()}
          <span
            className={
              passedTests === tests.length
                ? "sum-metric sum-tests ok"
                : "sum-metric sum-tests failed"
            }
            title={t("exchange.testsTitle")}
          >
            {t("exchange.testsSummary", { passed: passedTests, total: tests.length })}
          </span>
        </>
      )}
      {separator()}
      <span
        className="sum-metric sum-clock"
        title={new Date(entry.ranAt).toLocaleString(i18n.language)}
      >
        {formatClock(entry.ranAt)}
      </span>

      <span className="toolbar-spacer" />

      <button
        type="button"
        className={copiedKey === "sum-body" ? "sec-btn copied" : "sec-btn"}
        title={copiedKey === "sum-body" ? t("common.copied") : t("exchange.copyResponseBody")}
        aria-label={t("exchange.copyResponseBody")}
        onClick={() => void copy(bodyText, "sum-body")}
      >
        {copiedKey === "sum-body" ? <IconCheck size={14} /> : <IconCopy size={14} />}
      </button>
      <button
        type="button"
        className="sec-btn"
        title={t("exchange.openInBrowser")}
        aria-label={t("exchange.openInBrowserAria")}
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
            title={t("common.moreActions")}
            aria-label={t("common.moreActions")}
          >
            <IconDotsVertical size={14} />
          </button>
        </Menu.Target>
        <Menu.Dropdown>
          <RequestActionItems entry={entry} />
          <Menu.Divider />
          <Menu.Label>{t("common.copy")}</Menu.Label>
          <Menu.Item leftSection={<IconCopy size={14} />} onClick={() => void copyText(bodyText)}>
            {t("exchange.responseBody")}
          </Menu.Item>
          <Menu.Item
            leftSection={<IconCopy size={14} />}
            onClick={() => void copyText(response.headers.map(([k, v]) => `${k}: ${v}`).join("\n"))}
          >
            {t("exchange.responseHeaders")}
          </Menu.Item>
          <Menu.Item
            leftSection={<IconCopy size={14} />}
            onClick={() => void copyText(request.headers.map(([k, v]) => `${k}: ${v}`).join("\n"))}
          >
            {t("exchange.requestHeaders")}
          </Menu.Item>
        </Menu.Dropdown>
      </Menu>
    </div>
  );
}
