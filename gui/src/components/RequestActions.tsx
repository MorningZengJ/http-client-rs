import { Menu } from "@mantine/core";
import {
  IconArrowUpRight,
  IconCopy,
  IconPlayerPlay,
  IconTerminal,
} from "@tabler/icons-react";
import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { toCurl } from "../curl";
import { copyText } from "../clipboard";
import { useStore } from "../store";
import type { HistoryEntry } from "../types";

/**
 * Open the source file and reveal the request's line (1-based in
 * `HttpRequest.line`; `pendingReveal` is 0-based). The reveal is set
 * before opening — same order as EditorPane's followJump — and dropped
 * again if the file never opened (openPath reports failures through
 * the notification panel instead of throwing, so a stale reveal must not
 * fire when the user opens that file later by hand).
 */
export async function jumpToEntry(entry: HistoryEntry): Promise<void> {
  const store = useStore.getState();
  store.setPendingReveal({
    path: entry.path,
    line: Math.max(entry.result.request.line - 1, 0),
    column: 0,
  });
  await store.openPath(entry.path);
  if (!useStore.getState().tabs.some((t) => t.path === entry.path)) {
    useStore.getState().setPendingReveal(null);
  }
}

/**
 * The shared action list for one history entry: jump / rerun, then the
 * copy group. Rendered both in HistoryPanel's row context menu and in
 * ExecutionSummary's ⋮ menu, so the two stay in sync.
 */
export function RequestActionItems({ entry }: { entry: HistoryEntry }): ReactNode {
  const { t } = useTranslation();
  const running = useStore((s) => s.running);
  const request = entry.result.request;
  return (
    <>
      <Menu.Item
        leftSection={<IconArrowUpRight size={14} />}
        onClick={() => void jumpToEntry(entry)}
      >
        {t("requestActions.jump")}
      </Menu.Item>
      <Menu.Item
        leftSection={<IconPlayerPlay size={14} />}
        disabled={running}
        onClick={() => void useStore.getState().rerunHistory(entry.id)}
      >
        {t("common.runAgain")}
      </Menu.Item>
      <Menu.Divider />
      <Menu.Item
        leftSection={<IconTerminal size={14} />}
        onClick={() => void copyText(toCurl(request))}
      >
        {t("requestActions.copyCurl")}
      </Menu.Item>
      <Menu.Item
        leftSection={<IconCopy size={14} />}
        onClick={() => void copyText(request.url)}
      >
        {t("requestActions.copyUrl")}
      </Menu.Item>
    </>
  );
}
