import { useEffect, useMemo, useState } from "react";
import { Button, ScrollArea, Text } from "@mantine/core";
import { useStore } from "../store";
import type { WorkspaceNode } from "../types";

function fileSuffix(name: string): string {
  const dot = name.lastIndexOf(".");
  return dot >= 0 ? name.slice(dot + 1) : "";
}

interface NodeRowProps {
  node: WorkspaceNode;
  depth: number;
  expanded: Set<string>;
  toggle: (path: string) => void;
  activePath: string | null;
}

function NodeRow({ node, depth, expanded, toggle, activePath }: NodeRowProps) {
  const openTreeFile = useStore((s) => s.openTreeFile);
  const removeFolder = useStore((s) => s.removeFolder);

  if (node.is_dir) {
    const isOpen = expanded.has(node.path);
    return (
      <>
        <div className="tree-row dir" style={{ paddingLeft: 8 + depth * 14 }}>
          <button
            type="button"
            className="tree-chevron"
            onClick={() => toggle(node.path)}
            aria-label={isOpen ? "Collapse" : "Expand"}
          >
            {isOpen ? "▾" : "▸"}
          </button>
          <span className="tree-name" title={node.path}>
            {node.name}
          </span>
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
              ×
            </button>
          )}
        </div>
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

  const suffix = fileSuffix(node.name);
  const isActive = activePath === node.path;
  return (
    <button
      type="button"
      className={`tree-row file ${isActive ? "active" : ""}`}
      style={{ paddingLeft: 8 + depth * 14 + 16 }}
      onClick={() => void openTreeFile(node.path)}
      title={node.path}
    >
      <span className={`file-suffix s-${suffix || "other"}`}>{suffix}</span>
      <span className="tree-name">{node.name}</span>
    </button>
  );
}

export function WorkspaceTree() {
  const roots = useStore((s) => s.workspaceRoots);
  const workspace = useStore((s) => s.workspace);
  const filePath = useStore((s) => s.filePath);
  const addFolder = useStore((s) => s.addFolder);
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
            title="Rescan workspace"
            onClick={() => void rescan()}
            disabled={!hasRoots}
          >
            ↻
          </button>
          <button
            type="button"
            className="panel-btn"
            title="Add folder"
            onClick={() => void addFolder()}
          >
            ＋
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
              activePath={filePath}
            />
          ))}
          {fileCount === 0 && (
            <Text size="xs" c="dimmed" p="sm">
              No .http files found in the mounted folders.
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
