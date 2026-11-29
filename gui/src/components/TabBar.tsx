import { ScrollArea, Tooltip } from "@mantine/core";
import { IconSettings, IconX } from "@tabler/icons-react";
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
 *
 * Settings is a singleton pseudo-tab rendered last: it shares this
 * strip but is not a file, so it never appears in the session restore.
 */
export function TabBar() {
  const { t } = useTranslation();
  const tabs = useStore((s) => s.tabs);
  const activePath = useStore((s) => s.activePath);
  const workspaceRoots = useStore((s) => s.workspaceRoots);
  const activateTab = useStore((s) => s.activateTab);
  const closeTab = useStore((s) => s.closeTab);
  const settingsOpen = useStore((s) => s.settingsOpen);
  const settingsActive = useStore((s) => s.settingsActive);
  const settingsDirty = useStore((s) => s.settingsDirty);
  const activateSettings = useStore((s) => s.activateSettings);
  const requestCloseSettings = useStore((s) => s.requestCloseSettings);

  if (tabs.length === 0 && workspaceRoots.length === 0 && !settingsOpen)
    return null;

  return (
    <div className="tab-bar" role="tablist" aria-label={t("tabs.openFilesAria")}>
      <ScrollArea.Autosize
        className="tab-scroll"
        mah="100%"
        type="never"
      >
        <div className="tab-strip">
          {tabs.map((tab) => {
            const isActive = !settingsActive && tab.path === activePath;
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

          {settingsOpen && (
            <div
              role="tab"
              aria-selected={settingsActive}
              tabIndex={settingsActive ? 0 : -1}
              className={`editor-tab settings-tab${settingsActive ? " active" : ""}`}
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
    </div>
  );
}
