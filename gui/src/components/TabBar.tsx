import { useState } from "react";
import { ScrollArea, Tooltip } from "@mantine/core";
import { IconPlus, IconX } from "@tabler/icons-react";
import { useStore } from "../store";
import { parentDir } from "../path";
import { NewFileDialog } from "./NewFileDialog";

/**
 * IDEA-style editor tab strip: click to activate, × to close (with an
 * unsaved-changes prompt handled by the store), middle-click to close.
 * The trailing + creates a file next to the active tab (or in the
 * first mounted root when no tab is open).
 */
export function TabBar() {
  const tabs = useStore((s) => s.tabs);
  const activePath = useStore((s) => s.activePath);
  const workspaceRoots = useStore((s) => s.workspaceRoots);
  const activateTab = useStore((s) => s.activateTab);
  const closeTab = useStore((s) => s.closeTab);
  const [newOpen, setNewOpen] = useState(false);

  if (tabs.length === 0 && workspaceRoots.length === 0) return null;

  // Default folder for the + dialog: beside the active file, else the
  // first mounted root (so the button works even with no tab open).
  const dir = (activePath ? parentDir(activePath) : "") || workspaceRoots[0] || "";
  const dirName = dir ? (dir.split(/[\\/]/).pop() ?? dir) : "";

  return (
    <div className="tab-bar" role="tablist" aria-label="Open files">
      <ScrollArea.Autosize
        className="tab-scroll"
        mah="100%"
        offsetScrollbars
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
                <span
                  className={`tab-suffix s-${tab.kind === "http" ? "http" : "json"}`}
                >
                  {tab.kind === "http" ? "http" : "json"}
                </span>
                <span className="tab-name">{tab.fileName}</span>
                {tab.dirty && (
                  <span className="tab-dirty" title="Unsaved changes">
                    •
                  </span>
                )}
                <Tooltip label="Close" withArrow openDelay={400}>
                  <button
                    type="button"
                    className="tab-close"
                    aria-label={`Close ${tab.fileName}`}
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
      {dir && (
        <>
          <button
            type="button"
            className="tab-add"
            title="New file"
            aria-label="New file"
            onClick={() => setNewOpen(true)}
          >
            <IconPlus size={16} />
          </button>
          <NewFileDialog
            dir={dir}
            dirName={dirName}
            kind="http"
            opened={newOpen}
            onClose={() => setNewOpen(false)}
          />
        </>
      )}
    </div>
  );
}
