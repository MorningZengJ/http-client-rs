import { useEffect, useMemo, useState } from "react";
import { Button, ScrollArea, Text } from "@mantine/core";
import { useTranslation } from "react-i18next";
import {
  IconBraces,
  IconChevronDown,
  IconChevronRight,
  IconFileCode,
  IconFileImport,
  IconFileText,
  IconFolder,
  IconFolderOpen,
  IconFolderPlus,
  IconPlus,
  IconRefresh,
  IconSettings,
  IconX,
} from "@tabler/icons-react";
import { useStore } from "../store";
import { useLayout } from "../layout";
import { NewFileDialog } from "./NewFileDialog";
import type { WorkspaceNode } from "../types";

interface NodeRowProps {
  node: WorkspaceNode;
  depth: number;
  expanded: Set<string>;
  toggle: (path: string) => void;
  activePath: string | null;
}

function NodeRow({ node, depth, expanded, toggle, activePath }: NodeRowProps) {
  const { t } = useTranslation();
  const openPath = useStore((s) => s.openPath);
  const removeFolder = useStore((s) => s.removeFolder);
  const [newOpen, setNewOpen] = useState(false);

  if (node.is_dir) {
    const isOpen = expanded.has(node.path);
    return (
      <>
        <div
          className="tree-row dir"
          style={{ paddingLeft: 8 + depth * 14 }}
          title={t("workspace.folderHint", { path: node.path })}
        >
          <button
            type="button"
            className="tree-chevron"
            onClick={() => toggle(node.path)}
            aria-label={isOpen ? t("common.collapse") : t("common.expand")}
          >
            {isOpen ? (
              <IconChevronDown size={14} />
            ) : (
              <IconChevronRight size={14} />
            )}
          </button>
          <span className="tree-folder-icon" aria-hidden="true">
            {isOpen ? <IconFolderOpen size={14} /> : <IconFolder size={14} />}
          </span>
          <span className="tree-name" title={node.path}>
            {node.name}
          </span>
          {/* IDEA-style: hover the folder, click ＋ to create a file in it. */}
          <button
            type="button"
            className="tree-new"
            title={t("workspace.newFileIn", { name: node.name })}
            aria-label={t("workspace.newFileIn", { name: node.name })}
            onClick={(e) => {
              e.stopPropagation();
              setNewOpen(true);
            }}
          >
            <IconPlus size={14} />
          </button>
          {depth === 0 && (
            <button
              type="button"
              className="tree-remove"
              title={t("workspace.removeRoot")}
              onClick={(e) => {
                e.stopPropagation();
                void removeFolder(node.path);
              }}
            >
              <IconX size={14} />
            </button>
          )}
        </div>
        <NewFileDialog
          dir={node.path}
          dirName={node.name}
          kind="http"
          opened={newOpen}
          onClose={() => setNewOpen(false)}
        />
        {isOpen &&
          node.children?.map((child) => (
            <NodeRow
              key={child.path}
              node={child}
              depth={depth + 1}
              expanded={expanded}
              toggle={toggle}
              activePath={activePath}
            />
          ))}
      </>
    );
  }

  const lower = node.name.toLowerCase();
  const isJson = lower.endsWith(".json") || lower.endsWith(".jsonc");
  const isHttp = lower.endsWith(".http") || lower.endsWith(".rest");
  const isCode =
    /\.(js|jsx|mjs|cjs|ts|tsx|mts|cts|html|htm|css|scss|less|xml|svg|md|markdown|ya?ml)$/.test(
      lower,
    );
  const isActive = activePath === node.path;
  return (
    <button
      type="button"
      className={`tree-row file ${isActive ? "active" : ""}`}
      style={{ paddingLeft: 8 + depth * 14 + 20 }}
      onClick={() => void openPath(node.path)}
      title={node.path}
      data-path={node.path}
    >
      <span
        className={`tree-file-icon ${
          isJson ? "f-json" : isHttp ? "f-http" : isCode ? "f-code" : "f-other"
        }`}
        aria-hidden="true"
      >
        {isJson ? (
          <IconBraces size={14} />
        ) : isCode ? (
          <IconFileCode size={14} />
        ) : (
          <IconFileText size={14} />
        )}
      </span>
      <span className="tree-name">{node.name}</span>
    </button>
  );
}

export function WorkspaceTree() {
  const { t } = useTranslation();
  const roots = useStore((s) => s.workspaceRoots);
  const workspace = useStore((s) => s.workspace);
  const activePath = useStore((s) => s.activePath);
  const addFolder = useStore((s) => s.addFolder);
  const openFilePicker = useStore((s) => s.openFilePicker);
  const rescan = useStore((s) => s.rescanWorkspace);

  // Expansion lives in the layout store so moving the window between
  // edges (remount) doesn't collapse the tree.
  const layoutExpanded = useLayout((s) => s.treeExpanded);
  const toggleTreeExpanded = useLayout((s) => s.toggleTreeExpanded);
  const expandRoots = useLayout((s) => s.expandRoots);

  // Mount roots expanded whenever the root set changes.
  useEffect(() => {
    expandRoots(roots);
  }, [roots, expandRoots]);

  // The active tab's ancestor chain is ALWAYS expanded (derived, not
  // written back), so switching tabs keeps the selected file visible
  // even when the user collapsed that branch. Files outside the
  // workspace roots contribute no ancestors → plain layout state.
  const expanded = useMemo(() => {
    if (!activePath) return layoutExpanded;
    const target = activePath.replace(/\\/g, "/");
    const forced = new Set<string>();
    const walk = (nodes: WorkspaceNode[]) => {
      for (const node of nodes) {
        if (!node.is_dir) continue;
        const dir = node.path.replace(/\\/g, "/");
        if (target.startsWith(dir + "/")) {
          forced.add(node.path);
          walk(node.children ?? []);
        }
      }
    };
    walk(workspace);
    if (forced.size === 0) return layoutExpanded;
    const merged = new Set(layoutExpanded);
    for (const path of forced) merged.add(path);
    return merged;
  }, [layoutExpanded, workspace, activePath]);

  // Scroll the selected file into view after each open/tab switch —
  // one frame later so the derived expansion above is already painted.
  useEffect(() => {
    if (!activePath) return;
    const frame = requestAnimationFrame(() => {
      const rows = document.querySelectorAll<HTMLElement>("[data-path]");
      for (const row of rows) {
        if (row.dataset.path === activePath) {
          row.scrollIntoView({ block: "nearest" });
          break;
        }
      }
    });
    return () => cancelAnimationFrame(frame);
  }, [activePath, workspace]);

  const toggle = toggleTreeExpanded;

  const hasRoots = roots.length > 0;
  const fileCount = useMemo(() => countFiles(workspace), [workspace]);

  return (
    <section className="workspace-panel">
      <div className="panel-label-row">
        <div className="panel-actions">
          <button
            type="button"
            className="panel-btn"
            title={t("workspace.openFile")}
            onClick={() => void openFilePicker()}
          >
            <IconFileImport size={16} />
          </button>
          <button
            type="button"
            className="panel-btn"
            title={t("workspace.rescan")}
            onClick={() => void rescan()}
            disabled={!hasRoots}
          >
            <IconRefresh size={16} />
          </button>
          <button
            type="button"
            className="panel-btn"
            title={t("workspace.addFolder")}
            onClick={() => void addFolder()}
          >
            <IconFolderPlus size={16} />
          </button>
          <button
            type="button"
            className="panel-btn"
            title={t("common.settings")}
            onClick={() => useStore.getState().openSettings()}
          >
            <IconSettings size={16} />
          </button>
        </div>
      </div>

      {!hasRoots ? (
        <div className="rail-empty">
          {t("workspace.empty")}
          <div style={{ marginTop: 10 }}>
            <Button size="xs" variant="default" onClick={() => void addFolder()}>
              {t("workspace.addFolderButton")}
            </Button>
          </div>
        </div>
      ) : (
        <ScrollArea.Autosize className="tree-scroll" mah="100%" offsetScrollbars>
          {workspace.map((node) => (
            <NodeRow
              key={node.path}
              node={node}
              depth={0}
              expanded={expanded}
              toggle={toggle}
              activePath={activePath}
            />
          ))}
          {fileCount === 0 && (
            <Text size="xs" c="dimmed" p="sm">
              {t("workspace.noFiles")}
            </Text>
          )}
        </ScrollArea.Autosize>
      )}
    </section>
  );
}

function countFiles(nodes: WorkspaceNode[]): number {
  let total = 0;
  for (const node of nodes) {
    if (node.is_dir) total += countFiles(node.children ?? []);
    else total += 1;
  }
  return total;
}
