import { IconSettings, IconX } from "@tabler/icons-react";
import { useTranslation } from "react-i18next";
import type { TabNode, TabRenderProps } from "react-resizable-panels";
import { useShallow } from "zustand/react/shallow";
import { tabMetaAt, useStore } from "../store";
import { displayName, type TabData } from "../workspaceModel";
import { FileKindIcon } from "./FileKindIcon";
import { Hint } from "./Hint";

/**
 * Renders one tab of a workspace tabset (see the Workspace's `renderTab`
 * prop). The library's props — role, ARIA, pointer/keyboard handling,
 * drag ref and data attributes — are spread onto the element; its
 * `className`/`style` are merged rather than replaced.
 */
export function WorkspaceTab({ tab, ...props }: { tab: TabNode<TabData> } & TabRenderProps) {
  const { t } = useTranslation();
  const closeTab = useStore((s) => s.closeTab);
  const requestCloseSettings = useStore((s) => s.requestCloseSettings);
  const storeTab = useStore(useShallow((s) => tabMetaAt(s.tabs, tab.id)));
  const isSettings = tab.data.kind === "settings";
  const isSelected = props["aria-selected"] === true || props["aria-selected"] === "true";

  const label = isSettings
    ? t("settings.title")
    : displayName(storeTab?.fileName ?? tab.title ?? tab.id);
  const fullLabel = tab.data.kind === "file" ? tab.data.path : label;

  return (
    <div
      {...props}
      className={`editor-tab${isSelected ? " active" : ""}${
        props.className ? ` ${props.className}` : ""
      }`}
      onClick={(event) => {
        props.onClick?.(event);
        // IDEA's always-select-opened-file: clicking a file tab focuses
        // its file globally and makes the workspace tree collapse its
        // selection to it (covering the case where the tab was already
        // active, where no model change follows).
        if (tab.data.kind === "file") {
          const store = useStore.getState();
          store.activateTab(tab.id);
          store.selectInTree(tab.id);
        }
      }}
      onAuxClick={(event) => {
        // Middle-click closes, like IDEA / VS Code.
        if (event.button !== 1) return;
        event.preventDefault();
        if (isSettings) void requestCloseSettings();
        else void closeTab(tab.id);
      }}
    >
      <span className={`tab-icon ${isSettings ? "f-settings" : `f-${storeTab?.kind ?? "file"}`}`}>
        {isSettings ? (
          <IconSettings size={16} />
        ) : (
          <FileKindIcon kind={storeTab?.kind ?? "file"} size={16} />
        )}
      </span>
      <Hint label={`${fullLabel} — ${t("tabs.switchHint")}`}>
        <span className="tab-name">{label}</span>
      </Hint>
      {storeTab?.dirty && (
        <span className="tab-dirty" title={t("tabs.unsaved")} aria-hidden="true" />
      )}
      <Hint label={t("tabs.close")}>
        <button
          type="button"
          className="tab-close"
          aria-label={
            isSettings
              ? t("settings.closeAria")
              : t("tabs.closeFile", {
                  file: storeTab?.fileName ?? tab.title ?? tab.id,
                })
          }
          onClick={(event) => {
            event.stopPropagation();
            if (isSettings) void requestCloseSettings();
            else void closeTab(tab.id);
          }}
        >
          <IconX size={14} />
        </button>
      </Hint>
    </div>
  );
}
