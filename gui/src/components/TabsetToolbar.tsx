import { Menu } from "@mantine/core";
import {
  IconArrowDown,
  IconArrowLeft,
  IconArrowRight,
  IconArrowUp,
  IconArrowsSplit,
  IconExternalLink,
  IconX,
} from "@tabler/icons-react";
import { useRef } from "react";
import { useTranslation } from "react-i18next";
import type { TabDropTarget, TabsetNode } from "react-resizable-panels";
import { workspaceBridge } from "../workspaceBridge";
import { findTabsetById, firstTabsetExcept, type SplitZone, type TabData } from "../workspaceModel";
import { Hint } from "./Hint";

/**
 * Split entry for one workspace tabset (IDEA's "Editor Split" menu),
 * rendered via the Workspace's `renderTabsetToolbar` prop. The active
 * tab of the tabset drives the split; "close window" migrates every
 * tab of the tabset to a neighbour first, so no file is ever lost.
 */
export function TabsetToolbar({ tabset }: { tabset: TabsetNode<TabData> }) {
  const { t } = useTranslation();
  const selected = tabset.tabs.find((tab) => tab.id === tabset.selectedId) ?? null;
  const model = workspaceBridge.getModel();
  const hasSibling = model !== null && firstTabsetExcept(model, tabset.id) !== null;
  const splitRef = useRef<HTMLButtonElement>(null);

  const splitActive = (zone: SplitZone) => {
    if (!selected) return;
    workspaceBridge.splitActiveTab(selected.id, zone, tabset.id);
  };
  const moveToNewWindow = () => {
    if (!selected) return;
    workspaceBridge.floatTab(selected.id);
  };

  const closeWindow = () => {
    if (!model || selected === null) return;
    const targetId = workspaceBridge.getActiveTabsetId();
    const targetTabset =
      (targetId && targetId !== tabset.id && findTabsetById(model, targetId)) ??
      firstTabsetExcept(model, tabset.id);
    if (!targetTabset) return; // the only window: nothing to migrate to
    for (const tab of tabset.tabs) {
      const target: TabDropTarget = { region: "center", tabsetId: targetTabset.id };
      workspaceBridge.moveTab(tab.id, target);
    }
    // The emptied tabset is folded away by the workspace's normalization;
    // closeTabset is the defensive no-op for the already-removed case.
    workspaceBridge.closeTabset(tabset.id);
  };

  return (
    <Menu position="bottom-end" withinPortal>
      <Hint target={splitRef} label={t("tabs.splitMenuAria")} />
      <Menu.Target>
        <button
          ref={splitRef}
          type="button"
          className="split-btn"
          aria-label={t("tabs.splitMenuAria")}
        >
          <IconArrowsSplit size={15} />
        </button>
      </Menu.Target>
      <Menu.Dropdown>
        <Menu.Item
          leftSection={<IconArrowLeft size={14} />}
          onClick={() => splitActive("left")}
          disabled={!selected}
        >
          {t("tabs.splitLeft")}
        </Menu.Item>
        <Menu.Item
          leftSection={<IconArrowRight size={14} />}
          onClick={() => splitActive("right")}
          disabled={!selected}
        >
          {t("tabs.splitRight")}
        </Menu.Item>
        <Menu.Item
          leftSection={<IconArrowUp size={14} />}
          onClick={() => splitActive("top")}
          disabled={!selected}
        >
          {t("tabs.splitUp")}
        </Menu.Item>
        <Menu.Item
          leftSection={<IconArrowDown size={14} />}
          onClick={() => splitActive("bottom")}
          disabled={!selected}
        >
          {t("tabs.splitDown")}
        </Menu.Item>
        <Menu.Item
          leftSection={<IconExternalLink size={14} />}
          onClick={moveToNewWindow}
          disabled={!selected}
        >
          {t("tabs.moveToNewWindow")}
        </Menu.Item>
        <Menu.Item
          leftSection={<IconX size={14} />}
          onClick={closeWindow}
          disabled={!selected || !hasSibling}
        >
          {t("tabs.closeWindow")}
        </Menu.Item>
      </Menu.Dropdown>
    </Menu>
  );
}
