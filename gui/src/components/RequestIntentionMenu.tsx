import { CheckIcon, Menu } from "@mantine/core";
import { IconPlayerPlay, IconTerminal } from "@tabler/icons-react";
import { useTranslation } from "react-i18next";
import { api } from "../api";
import { toCurl } from "../curl";
import { copyText } from "../clipboard";
import { notify } from "../notifications";
import { useStore, type OpenTab } from "../store";

/**
 * Where the intention popup opens: the request on the cursor line plus
 * the caret's pixel position inside `.monaco-root` (which hosts the
 * anchor as its positioned child). `null` = closed.
 */
export interface IntentionAnchor {
  requestIndex: number;
  /** 1-based request line, passed to `resolve_request` for the copy. */
  line: number;
  top: number;
  left: number;
}

/**
 * IDEA-style intention menu for the request under the caret (Alt+Enter
 * on a request line): run it with the tab's environment, switch the
 * environment (flat list — the environments ride the same menu), or
 * convert to cURL and copy it. The cURL resolution happens at click
 * time against the store's latest tab state, not this render's
 * snapshot, so switching the environment in this menu and then copying
 * resolves with the freshly selected environment.
 */
export function RequestIntentionMenu({
  anchor,
  tab,
  onClose,
}: {
  anchor: IntentionAnchor | null;
  tab: OpenTab;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const running = useStore((s) => s.running);
  const request = anchor
    ? (tab.requests.find(
        (candidate) => candidate.index === anchor.requestIndex,
      ) ?? null)
    : null;

  // Same path as run_request's runAtCursor: select the request, then
  // run it with the tab's environment (the store saves dirty buffers
  // first and reports failures through the notification panel).
  const runRequest = () => {
    if (!request) return;
    const store = useStore.getState();
    store.selectRequest(request.index);
    void store.runSelected();
  };

  const copyCurl = async () => {
    if (!anchor) return;
    const current =
      useStore.getState().tabs.find(
        (candidate) => candidate.path === tab.path,
      ) ?? tab;
    try {
      const dto = await api.resolveRequest(
        current.path,
        current.content,
        anchor.line,
        current.activeEnv,
        useStore.getState().workspaceRoots,
      );
      if (!dto.request) {
        notify({
          level: "error",
          title: t("requestActions.copyCurlFailed"),
          detail: t("requestActions.copyCurlNoRequest"),
          source: t("source.run"),
        });
        return;
      }
      await copyText(toCurl(dto.request));
      // A degraded resolution (unreadable env file, failed header rule)
      // still copies — tell the user what got lost.
      if (dto.warning) {
        notify({
          level: "warning",
          title: t("requestActions.copyCurlWarning"),
          detail: dto.warning,
          source: t("source.run"),
        });
      }
    } catch (error) {
      notify({
        level: "error",
        title: t("requestActions.copyCurlFailed"),
        detail: String(error),
        source: t("source.run"),
      });
    }
  };

  // 14px placeholders keep every label aligned with the other app menus,
  // whether or not the row carries a visible indicator.
  const emptySlot = <span style={{ width: 14, display: "inline-block" }} />;
  const checkSlot = <CheckIcon size={14} />;

  // IDEA highlights the first entry the moment the menu opens, so
  // Alt+Enter → Enter runs without an extra ArrowDown. Mantine's default
  // focus placeholder would leave nothing highlighted (its docs say to
  // disable it for custom focus management); `data-autofocus` then picks
  // the first row. The Run row is disabled while a request is in
  // flight and a disabled item cannot take focus, so it falls through
  // to the first environment row.
  const runAutofocus = !running;

  return (
    <Menu
      opened={anchor !== null}
      onChange={(open) => {
        if (!open) onClose();
      }}
      position="bottom-start"
      shadow="md"
      withInitialFocusPlaceholder={false}
      classNames={{
        dropdown: "tool-menu",
        item: "tool-menu-item",
        label: "tool-menu-label",
        divider: "tool-menu-divider",
      }}
    >
      <Menu.Target>
        {/* Zero-size caret anchor inside .monaco-root (position:relative). */}
        <div
          style={{
            position: "absolute",
            top: anchor?.top ?? 0,
            left: anchor?.left ?? 0,
            width: 0,
            height: 0,
          }}
        />
      </Menu.Target>
      <Menu.Dropdown>
        {request && (
          <Menu.Item
            leftSection={<IconPlayerPlay size={14} />}
            disabled={running}
            data-autofocus={runAutofocus || undefined}
            onClick={runRequest}
          >
            {tab.activeEnv
              ? t("requestActions.runWithEnv", { env: tab.activeEnv })
              : t("requestActions.run")}
          </Menu.Item>
        )}
        <Menu.Label>{t("requestActions.switchEnvironment")}</Menu.Label>
        <Menu.Item
          leftSection={tab.activeEnv === null ? checkSlot : emptySlot}
          data-autofocus={!runAutofocus || undefined}
          onClick={() => useStore.getState().setActiveEnv(null, tab.path)}
        >
          {t("requestActions.noEnv")}
        </Menu.Item>
        {tab.environments.map((env) => (
          <Menu.Item
            key={env}
            leftSection={env === tab.activeEnv ? checkSlot : emptySlot}
            onClick={() => useStore.getState().setActiveEnv(env, tab.path)}
          >
            {env}
          </Menu.Item>
        ))}
        <Menu.Divider />
        <Menu.Item
          leftSection={<IconTerminal size={14} />}
          onClick={() => void copyCurl()}
        >
          {t("requestActions.copyCurlFull")}
        </Menu.Item>
      </Menu.Dropdown>
    </Menu>
  );
}
