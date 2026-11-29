import { Menu, ScrollArea, Tooltip } from "@mantine/core";
import {
  IconArrowDown,
  IconArrowLeft,
  IconArrowRight,
  IconArrowUp,
  IconArrowsSplit,
  IconExternalLink,
  IconSettings,
  IconX,
} from "@tabler/icons-react";
import { useTranslation } from "react-i18next";
import { useStore, type OpenTab } from "../store";
import {
  useEditorLayout,
  findLeaf,
  findSiblingNode,
  MAIN_LEAF_ID,
  type SplitZone,
} from "../editorLayout";
import { startTabDrag, consumeTabDragSuppress } from "../tabDrag";
import { FileKindIcon } from "./FileKindIcon";

/** Tab label without the file extension; falls back to the raw name if the
 *  whole name is an extension (e.g. ".env"). Full path stays in the tooltip. */
export const displayName = (name: string) => {
  const stripped = name.replace(/\.[^.]+$/, "");
  return stripped || name;
};

/**
 * One editor window's tab strip (IDEA-style): click to activate, × to
 * close (with an unsaved-changes prompt handled by the store),
 * middle-click to close, drag to reorder / move / split. Settings is a
 * singleton pseudo-tab rendered in the main window only: it shares that
 * strip but is not a file, so it never appears in the session restore.
 */
export function TabBar({ leafId }: { leafId: string }) {
  const { t } = useTranslation();
  const leaf = useEditorLayout((s) => findLeaf(s.layout, leafId));
  const layout = useEditorLayout((s) => s.layout);
  const drag = useEditorLayout((s) => s.drag);
  const preview = useEditorLayout((s) => s.preview);
  const storeTabs = useStore((s) => s.tabs);
  const activateTabInLeaf = useEditorLayout((s) => s.activateTab);
  const closeTab = useStore((s) => s.closeTab);
  const settingsOpen = useStore((s) => s.settingsOpen);
  const settingsActive = useStore((s) => s.settingsActive);
  const settingsDirty = useStore((s) => s.settingsDirty);
  const activateSettings = useStore((s) => s.activateSettings);
  const requestCloseSettings = useStore((s) => s.requestCloseSettings);

  const isMain = leafId === MAIN_LEAF_ID;
  const tabs: OpenTab[] = (leaf?.tabs ?? [])
    .map((path) => storeTabs.find((tab) => tab.path === path))
    .filter((tab): tab is OpenTab => tab !== undefined);
  const activePath = leaf?.activeTabId ?? null;
  const hasSibling = findSiblingNode(layout, leafId) !== null;

  const splitActive = (zone: SplitZone) => {
    if (!activePath) return;
    useEditorLayout.getState().splitLeaf(leafId, zone, activePath);
  };
  const moveToNewWindow = () => {
    if (!activePath) return;
    useEditorLayout.getState().splitLeaf(leafId, "right", activePath);
  };

  return (
    <div className="tab-bar" data-leaf-strip={leafId}>
      <ScrollArea.Autosize className="tab-scroll" mah="100%" type="never">
        <div
          className="tab-strip"
          role="tablist"
          aria-label={t("tabs.openFilesAria")}
        >
          {tabs.map((tab) => {
            const isActive =
              !(isMain && settingsActive) && tab.path === activePath;
            const isDragging =
              drag?.fromLeafId === leafId && drag.path === tab.path;
            const dropHot =
              preview?.kind === "reorder" &&
              preview.leafId === leafId &&
              preview.targetPath === tab.path;
            return (
              <div
                key={tab.path}
                role="tab"
                aria-selected={isActive}
                tabIndex={isActive ? 0 : -1}
                className={`editor-tab${isActive ? " active" : ""}${
                  isDragging ? " dragging" : ""
                }${dropHot ? " drop-hot" : ""}`}
                data-tab-path={tab.path}
                title={tab.path}
                onPointerDown={(e) => startTabDrag(leafId, tab.path, e)}
                onClick={() => {
                  if (consumeTabDragSuppress()) return;
                  activateTabInLeaf(leafId, tab.path);
                }}
                onKeyDown={(e) => {
                  if (e.key === "Enter" || e.key === " ") {
                    e.preventDefault();
                    activateTabInLeaf(leafId, tab.path);
                  }
                }}
                onAuxClick={(e) => {
                  // Middle-click closes, like IDEA / VS Code.
                  if (e.button === 1) {
                    e.preventDefault();
                    void closeTab(tab.path);
                  }
                }}
              >
                <span className={`tab-icon f-${tab.kind}`}>
                  <FileKindIcon kind={tab.kind} size={16} />
                </span>
                <span className="tab-name">{displayName(tab.fileName)}</span>
                {tab.dirty && (
                  <span
                    className="tab-dirty"
                    title={t("tabs.unsaved")}
                    aria-hidden="true"
                  />
                )}
                <Tooltip label={t("tabs.close")} withArrow openDelay={400}>
                  <button
                    type="button"
                    className="tab-close"
                    aria-label={t("tabs.closeFile", {
                      file: tab.fileName,
                    })}
                    onClick={(e) => {
                      e.stopPropagation();
                      void closeTab(tab.path);
                    }}
                  >
                    <IconX size={14} />
                  </button>
                </Tooltip>
              </div>
            );
          })}

          {isMain && settingsOpen && (
            <div
              role="tab"
              aria-selected={settingsActive}
              tabIndex={settingsActive ? 0 : -1}
              className={`editor-tab settings-tab${
                settingsActive ? " active" : ""
              }`}
              title={t("settings.title")}
              onClick={() => activateSettings()}
              onKeyDown={(e) => {
                if (e.key === "Enter" || e.key === " ") {
                  e.preventDefault();
                  activateSettings();
                }
              }}
              onAuxClick={(e) => {
                if (e.button === 1) {
                  e.preventDefault();
                  void requestCloseSettings();
                }
              }}
            >
              <span className="tab-icon f-settings">
                <IconSettings size={16} />
              </span>
              <span className="tab-name">{t("settings.title")}</span>
              {settingsDirty && (
                <span
                  className="tab-dirty"
                  title={t("tabs.unsaved")}
                  aria-hidden="true"
                />
              )}
              <Tooltip label={t("tabs.close")} withArrow openDelay={400}>
                <button
                  type="button"
                  className="tab-close"
                  aria-label={t("settings.closeAria")}
                  onClick={(e) => {
                    e.stopPropagation();
                    void requestCloseSettings();
                  }}
                >
                  <IconX size={14} />
                </button>
              </Tooltip>
            </div>
          )}
        </div>
      </ScrollArea.Autosize>

      {/* Split entry for this window (IDEA's Editor Split menu). */}
      <Menu position="bottom-end" withinPortal>
        <Menu.Target>
          <button
            type="button"
            className="split-btn"
            aria-label={t("tabs.splitMenuAria")}
            title={t("tabs.splitMenuAria")}
          >
            <IconArrowsSplit size={15} />
          </button>
        </Menu.Target>
        <Menu.Dropdown>
          <Menu.Item
            leftSection={<IconArrowLeft size={14} />}
            onClick={() => splitActive("left")}
            disabled={!activePath}
          >
            {t("tabs.splitLeft")}
          </Menu.Item>
          <Menu.Item
            leftSection={<IconArrowRight size={14} />}
            onClick={() => splitActive("right")}
            disabled={!activePath}
          >
            {t("tabs.splitRight")}
          </Menu.Item>
          <Menu.Item
            leftSection={<IconArrowUp size={14} />}
            onClick={() => splitActive("top")}
            disabled={!activePath}
          >
            {t("tabs.splitUp")}
          </Menu.Item>
          <Menu.Item
            leftSection={<IconArrowDown size={14} />}
            onClick={() => splitActive("bottom")}
            disabled={!activePath}
          >
            {t("tabs.splitDown")}
          </Menu.Item>
          <Menu.Item
            leftSection={<IconExternalLink size={14} />}
            onClick={moveToNewWindow}
            disabled={!activePath}
          >
            {t("tabs.moveToNewWindow")}
          </Menu.Item>
          <Menu.Item
            leftSection={<IconX size={14} />}
            onClick={() => useEditorLayout.getState().removeLeaf(leafId)}
            disabled={!hasSibling}
          >
            {t("tabs.closeWindow")}
          </Menu.Item>
        </Menu.Dropdown>
      </Menu>
    </div>
  );
}
