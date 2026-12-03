import { useEffect, useState } from "react";
import { Menu } from "@mantine/core";
import {
  IconCopy,
  IconDownload,
  IconFileImport,
  IconFolderPlus,
  IconInfoCircle,
  IconMenu2,
  IconMinus,
  IconRefresh,
  IconSettings,
  IconSquare,
  IconX,
} from "@tabler/icons-react";
import { isTauri } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useTranslation } from "react-i18next";
import appIcon from "../../src-tauri/icons/32x32.png";
import { basename } from "../path";
import { useStore } from "../store";
import { useUpdates } from "../updates";

const MENU_CLASSES = {
  dropdown: "tool-menu titlebar-menu",
  item: "tool-menu-item",
  label: "tool-menu-label",
  divider: "tool-menu-divider",
} as const;

/** Folder name of the first workspace root, or null when none is open. */
export function workspaceLabel(roots: string[]): string | null {
  const root = roots[0]?.replace(/[\\/]+$/, "");
  if (!root) return null;
  return basename(root) || null;
}

/**
 * IDEA-style custom title bar. The window is undecorated
 * (`decorations: false` in tauri.conf.json), so this component owns the
 * drag area, the main menu, and the Windows-style window controls.
 *
 * `data-tauri-drag-region="deep"` makes the whole bar draggable while
 * Tauri's script skips buttons/inputs/interactive roles, so only the
 * background gaps drag. Double-clicking a gap toggles maximize natively.
 */
export function TitleBar() {
  const { t } = useTranslation();
  const roots = useStore((s) => s.workspaceRoots);
  const addFolder = useStore((s) => s.addFolder);
  const openFilePicker = useStore((s) => s.openFilePicker);
  const rescanWorkspace = useStore((s) => s.rescanWorkspace);
  const openSettings = useStore((s) => s.openSettings);
  // Computed per render (not module scope) so tests can toggle Tauri mode.
  const desktop = isTauri();
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    if (!desktop) return;
    const win = getCurrentWindow();
    let disposed = false;
    let unlisten: (() => void) | undefined;

    const sync = () => {
      void win
        .isMaximized()
        .then((value) => {
          if (!disposed) setMaximized(value);
        })
        .catch(() => undefined);
    };

    sync();
    void win
      .onResized(sync)
      .then((stop) => {
        if (disposed) stop();
        else unlisten = stop;
      })
      .catch(() => undefined);

    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [desktop]);

  const label = workspaceLabel(roots);
  const projectName = label ?? t("titleBar.untitled");

  const close = () => {
    if (!desktop) return;
    // Emits onCloseRequested, so App.tsx flushes dirty buffers first.
    void getCurrentWindow()
      .close()
      .catch(() => undefined);
  };
  const minimize = () => {
    if (!desktop) return;
    void getCurrentWindow()
      .minimize()
      .catch(() => undefined);
  };
  const toggleMaximize = () => {
    if (!desktop) return;
    const win = getCurrentWindow();
    void win
      .toggleMaximize()
      .then(() => win.isMaximized())
      .then(setMaximized)
      .catch(() => undefined);
  };

  return (
    <header className="titlebar" data-tauri-drag-region="deep">
      <img className="titlebar-icon" src={appIcon} alt="" aria-hidden draggable={false} />

      <Menu position="bottom-start" shadow="md" classNames={MENU_CLASSES}>
        <Menu.Target>
          <button
            type="button"
            className="titlebar-btn"
            aria-label={t("titleBar.menu")}
            title={t("titleBar.menu")}
          >
            <IconMenu2 size={16} />
          </button>
        </Menu.Target>
        <Menu.Dropdown>
          <Menu.Item
            leftSection={<IconFileImport size={14} />}
            onClick={() => void openFilePicker()}
          >
            {t("titleBar.openFile")}
          </Menu.Item>
          <Menu.Item leftSection={<IconFolderPlus size={14} />} onClick={() => void addFolder()}>
            {t("titleBar.openFolder")}
          </Menu.Item>
          <Menu.Item
            leftSection={<IconRefresh size={14} />}
            disabled={roots.length === 0}
            onClick={() => void rescanWorkspace()}
          >
            {t("titleBar.rescan")}
          </Menu.Item>
          <Menu.Divider />
          <Menu.Item leftSection={<IconSettings size={14} />} onClick={() => openSettings()}>
            {t("common.settings")}
          </Menu.Item>
          <Menu.Item
            leftSection={<IconDownload size={14} />}
            disabled={!desktop}
            onClick={() => void useUpdates.getState().checkNow()}
          >
            {t("titleBar.checkUpdates")}
          </Menu.Item>
          <Menu.Item
            leftSection={<IconInfoCircle size={14} />}
            onClick={() => openSettings("about")}
          >
            {t("titleBar.about", { name: t("settings.about.appName") })}
          </Menu.Item>
          <Menu.Divider />
          <Menu.Item leftSection={<IconX size={14} />} disabled={!desktop} onClick={close}>
            {t("titleBar.exit")}
          </Menu.Item>
        </Menu.Dropdown>
      </Menu>

      <span
        className="titlebar-workspace"
        aria-label={t("titleBar.workspaceAria", { name: projectName })}
      >
        <span className={label ? "titlebar-workspace-name" : "titlebar-workspace-name is-empty"}>
          {projectName}
        </span>
        {roots.length > 1 && (
          <span className="titlebar-root-count">
            {t("titleBar.moreRoots", { count: roots.length - 1 })}
          </span>
        )}
      </span>

      <div className="titlebar-spacer" />

      {desktop && (
        <div className="titlebar-controls" data-tauri-drag-region="false">
          <button
            type="button"
            className="titlebar-control"
            aria-label={t("titleBar.minimize")}
            title={t("titleBar.minimize")}
            onClick={minimize}
          >
            <IconMinus size={14} />
          </button>
          <button
            type="button"
            className="titlebar-control"
            aria-label={maximized ? t("titleBar.restore") : t("titleBar.maximize")}
            title={maximized ? t("titleBar.restore") : t("titleBar.maximize")}
            onClick={toggleMaximize}
          >
            {maximized ? <IconCopy size={13} /> : <IconSquare size={12} />}
          </button>
          <button
            type="button"
            className="titlebar-control close"
            aria-label={t("titleBar.closeWindow")}
            title={t("titleBar.closeWindow")}
            onClick={close}
          >
            <IconX size={15} />
          </button>
        </div>
      )}
    </header>
  );
}
