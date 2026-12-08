import { normalizePath } from "../../path";
import type { WorkspaceNode } from "../../types";
import type { FlatNode, RootEntry, TreeRow } from "../../workspaceSelection";

/** One pass over the scanned tree used by every WorkspaceTree lookup. */
export interface WorkspaceIndex {
  byPath: Map<string, WorkspaceNode>;
  rootPairs: RootEntry[];
  flat: FlatNode[];
  flatIndex: Map<string, number>;
  rows: TreeRow[];
  rowIndex: Map<string, number>;
  fileCount: number;
}

/**
 * Build the tree's lookup structures in one memoized call instead of five
 * separate tree walks on every render/expansion change.
 */
export function buildWorkspaceIndex(
  workspace: WorkspaceNode[],
  roots: string[],
  expanded: ReadonlySet<string>,
): WorkspaceIndex {
  const byPath = new Map<string, WorkspaceNode>();
  let fileCount = 0;
  const index = (nodes: WorkspaceNode[]) => {
    for (const node of nodes) {
      byPath.set(node.path, node);
      if (node.is_dir) index(node.children ?? []);
      else fileCount += 1;
    }
  };
  index(workspace);

  const normalized = new Map<string, WorkspaceNode>();
  for (const [path, node] of byPath) normalized.set(normalizePath(path), node);
  const rootPairs: RootEntry[] = roots.map((root) => ({
    root,
    node: normalized.get(normalizePath(root)) ?? null,
  }));
  const rows: TreeRow[] = [];
  const rowIndex = new Map<string, number>();
  const pushRow = (row: TreeRow) => {
    rowIndex.set(row.kind === "missing" ? row.path : row.node.path, rows.length);
    rows.push(row);
  };

  const flat: FlatNode[] = [];
  const flatIndex = new Map<string, number>();
  const walk = (node: WorkspaceNode, depth: number) => {
    flat.push({ path: node.path, name: node.name, isDir: node.is_dir, depth });
    flatIndex.set(node.path, flat.length - 1);
    pushRow({ kind: "node", node, depth });
    if (node.is_dir && expanded.has(node.path)) {
      for (const child of node.children ?? []) walk(child, depth + 1);
    }
  };
  for (const pair of rootPairs) {
    if (pair.node) walk(pair.node, 0);
    else pushRow({ kind: "missing", path: pair.root });
  }
  // Nodes not reachable from a mounted root still render in the legacy
  // flat list (defensive: scan/layout can briefly disagree).
  for (const node of workspace) {
    if (!flatIndex.has(node.path)) walk(node, 0);
  }

  return { byPath, rootPairs, flat, flatIndex, rows, rowIndex, fileCount };
}
