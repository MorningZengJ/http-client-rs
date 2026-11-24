import { useEffect, useMemo, useState } from "react";
import { Button, ScrollArea, Text } from "@mantine/core";
import {
  IconBraces,
  IconChevronDown,
  IconChevronRight,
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
          title={`${node.path} — hover ＋ to create a file here`}
        >
          <button
            type="button"
            className="tree-chevron"
            onClick={() => toggle(node.path)}
            aria-label={isOpen ? "Collapse" : "Expand"}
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
            title={`New file in ${node.name}`}
            aria-label={`New file in ${node.name}`}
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
              title="Remove from workspace"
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
  const isJson = lower.endsWith(".json");
  const isHttp = lower.endsWith(".http") || lower.endsWith(".rest");
  const isActive = activePath === node.path;
  return (
    <button
      type="button"
      className={`tree-row file ${isActive ? "active" : ""}`}
      style={{ paddingLeft: 8 + depth * 14 + 20 }}
      onClick={() => void openPath(node.path)}
      title={node.path}
    >
      <span
        className={`tree-file-icon ${isJson ? "f-json" : isHttp ? "f-http" : "f-other"}`}
        aria-hidden="true"
      >
        {isJson ? <IconBraces size={14} /> : <IconFileText size={14} />}
      </span>
      <span className="tree-name">{node.name}</span>
    </button>
  );
}

export function WorkspaceTree() {
  const roots = useStore((s) => s.workspaceRoots);
  const workspace = useStore((s) => s.workspace);
  const activePath = useStore((s) => s.activePath);
  const addFolder = useStore((s) => s.addFolder);
  const openFilePicker = useStore((s) => s.openFilePicker);
  const rescan = useStore((s) => s.rescanWorkspace);

  const [expanded, setExpanded] = useState<Set<string>>(() => new Set(roots));

  // Mount roots expanded whenever the root set changes.
  useEffect(() => {
    setExpanded((prev) => {
      const next = new Set(prev);
      for (const root of roots) next.add(root);
      return next;
    });
  }, [roots]);

  const toggle = (path: string) =>
    setExpanded((prev) => {
      const next = new Set(prev);
      if (next.has(path)) next.delete(path);
      else next.add(path);
      return next;
    });

  const hasRoots = roots.length > 0;
  const fileCount = useMemo(() => countFiles(workspace), [workspace]);

  return (
    <section className="workspace-panel">
      <div className="panel-label-row">
        <span className="panel-label">Workspace</span>
        <div className="panel-actions">
          <button
            type="button"
            className="panel-btn"
            title="Open file…"
            onClick={() => void openFilePicker()}
          >
            <IconFileImport size={16} />
          </button>
          <button
            type="button"
            className="panel-btn"
            title="Rescan workspace"
            onClick={() => void rescan()}
            disabled={!hasRoots}
          >
            <IconRefresh size={16} />
          </button>
          <button
            type="button"
            className="panel-btn"
            title="Add folder"
            onClick={() => void addFolder()}
          >
            <IconFolderPlus size={16} />
          </button>
          <button
            type="button"
            className="panel-btn"
            title="Settings"
            onClick={() => useStore.getState().openSettings()}
          >
            <IconSettings size={16} />
          </button>
        </div>
      </div>

      {!hasRoots ? (
        <div className="rail-empty">
          Add a folder to browse its <strong>.http</strong> files here.
          <div style={{ marginTop: 10 }}>
            <Button size="xs" variant="default" onClick={() => void addFolder()}>
              Add folder…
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
              No .http files found in the mounted folders. Hover a folder and
              click ＋ to create one.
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
