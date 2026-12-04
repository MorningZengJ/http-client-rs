import { normalizePath, isPathWithin, samePath } from "./path";
import type { WorkspaceNode } from "./types";

/** One tree row in render order. */
export interface FlatNode {
  path: string;
  name: string;
  isDir: boolean;
  depth: number;
}

/** Depth-first rows, only descending into expanded directories. */
export function flattenVisible(nodes: WorkspaceNode[], expanded: ReadonlySet<string>): FlatNode[] {
  const out: FlatNode[] = [];
  const walk = (list: WorkspaceNode[], depth: number) => {
    for (const node of list) {
      out.push({
        path: node.path,
        name: node.name,
        isDir: node.is_dir,
        depth,
      });
      if (node.is_dir && expanded.has(node.path)) {
        walk(node.children ?? [], depth + 1);
      }
    }
  };
  walk(nodes, 0);
  return out;
}

/** One row of the flattened render list (missing mounts included). */
export type TreeRow =
  { kind: "missing"; path: string } | { kind: "node"; node: WorkspaceNode; depth: number };

/**
 * Flatten mounted roots into render order for windowed rendering.
 * Unlike `flattenVisible`, this keeps stale (missing) roots — they are
 * rows the tree shows so the user can remove them.
 */
export function flattenRoots(rootPairs: RootEntry[], expanded: ReadonlySet<string>): TreeRow[] {
  const out: TreeRow[] = [];
  const walk = (node: WorkspaceNode, depth: number) => {
    out.push({ kind: "node", node, depth });
    if (node.is_dir && expanded.has(node.path)) {
      for (const child of node.children ?? []) walk(child, depth + 1);
    }
  };
  for (const pair of rootPairs) {
    if (pair.node) walk(pair.node, 0);
    else out.push({ kind: "missing", path: pair.root });
  }
  return out;
}

/** Inclusive visible range between two rows, regardless of direction. */
export function rangePaths(flat: FlatNode[], anchor: string, target: string): string[] | null {
  const a = flat.findIndex((node) => node.path === anchor);
  const b = flat.findIndex((node) => node.path === target);
  if (a < 0 || b < 0) return null;
  const [start, end] = a <= b ? [a, b] : [b, a];
  return flat.slice(start, end + 1).map((node) => node.path);
}

/**
 * Deduplicate by normalized path and drop paths covered by another
 * selected ancestor. Selection order is otherwise preserved.
 */
export function topmostPaths(paths: Iterable<string>): string[] {
  const seen = new Set<string>();
  const unique: string[] = [];
  for (const path of paths) {
    const key = normalizePath(path);
    if (seen.has(key)) continue;
    seen.add(key);
    unique.push(path);
  }
  return unique.filter(
    (path) => !unique.some((other) => other !== path && isPathWithin(path, other)),
  );
}

/** Every node in the full tree (collapsed subtrees included), by path. */
export function indexNodes(nodes: WorkspaceNode[]): Map<string, WorkspaceNode> {
  const map = new Map<string, WorkspaceNode>();
  const walk = (list: WorkspaceNode[]) => {
    for (const node of list) {
      map.set(node.path, node);
      walk(node.children ?? []);
    }
  };
  walk(nodes);
  return map;
}

/**
 * Directory paths from the root down to `target`'s parent, in render
 * order. `null` when `target` is not in the tree; `[]` for a file that is
 * itself a top-level node. Returned paths use the scanned tree's spelling
 * so they match `treeExpanded` keys exactly; comparisons are Windows-aware.
 */
export function ancestorDirectories(nodes: WorkspaceNode[], target: string): string[] | null {
  const walk = (list: WorkspaceNode[], trail: string[]): string[] | null => {
    for (const node of list) {
      if (samePath(node.path, target)) return trail;
      if (node.is_dir && isPathWithin(target, node.path)) {
        const found = walk(node.children ?? [], [...trail, node.path]);
        if (found) return found;
      }
    }
    return null;
  };
  return walk(nodes, []);
}

/** One persisted workspace root paired with its scanned tree, if any. */
export interface RootEntry {
  root: string;
  /** `null` when the mounted folder no longer exists. */
  node: WorkspaceNode | null;
}

/**
 * Pair every persisted root with its scanned node. Preserves mount
 * order, tolerates case/separator differences, and flags stale roots
 * (`node === null`) so the tree can show them for removal.
 */
export function rootEntries(roots: string[], nodes: WorkspaceNode[]): RootEntry[] {
  const scanned = new Map(nodes.map((node) => [normalizePath(node.path), node]));
  return roots.map((root) => ({
    root,
    node: scanned.get(normalizePath(root)) ?? null,
  }));
}

/**
 * The selection to show when the opened file changes (IDEA's
 * always-select-opened-file): collapse to the single requested path when
 * it exists in the tree, or clear the selection when it doesn't.
 */
export function collapseSelection(
  requested: string,
  inTree: boolean,
): { selected: Set<string>; anchor: string | null } {
  if (!inTree) return { selected: new Set(), anchor: null };
  return { selected: new Set([requested]), anchor: requested };
}

/** Subset of `paths` that lives under one of the `prefixes`. */
export function pathsTouchedBy(paths: string[], prefixes: string[]): string[] {
  return paths.filter((path) => prefixes.some((prefix) => isPathWithin(path, prefix)));
}
