import { ScrollArea, Tooltip } from "@mantine/core";
import { IconX } from "@tabler/icons-react";
import { useTranslation } from "react-i18next";
import { useStore } from "../store";
import { FileKindIcon } from "./FileKindIcon";

/** Tab label without the file extension; falls back to the raw name if the
 *  whole name is an extension (e.g. ".env"). Full path stays in the tooltip. */
const displayName = (name: string) => {
  const stripped = name.replace(/\.[^.]+$/, "");
  return stripped || name;
};

/**
 * IDEA-style editor tab strip: click to activate, × to close (with an
 * unsaved-changes prompt handled by the store), middle-click to close.
 * File creation lives in the workspace tree (hover a folder → ＋).
 */
export function TabBar() {
  const { t } = useTranslation();
  const tabs = useStore((s) => s.tabs);
  const activePath = useStore((s) => s.activePath);
  const workspaceRoots = useStore((s) => s.workspaceRoots);
  const activateTab = useStore((s) => s.activateTab);
  const closeTab = useStore((s) => s.closeTab);

  if (tabs.length === 0 && workspaceRoots.length === 0) return null;

  return (
    <div className="tab-bar" role="tablist" aria-label={t("tabs.openFilesAria")}>
      <ScrollArea.Autosize
        className="tab-scroll"
        mah="100%"
        type="never"
      >
        <div className="tab-strip">
          {tabs.map((tab) => {
            const isActive = tab.path === activePath;
            return (
              <div
                key={tab.path}
                role="tab"
                aria-selected={isActive}
                tabIndex={isActive ? 0 : -1}
                className={`editor-tab${isActive ? " active" : ""}`}
                title={tab.path}
                onClick={() => activateTab(tab.path)}
                onKeyDown={(e) => {
                  if (e.key === "Enter" || e.key === " ") {
                    e.preventDefault();
                    activateTab(tab.path);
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
        </div>
      </ScrollArea.Autosize>
    </div>
  );
}
