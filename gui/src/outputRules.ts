import { normalizePath } from "./path";
import type { OutputRule, WorkspaceNode } from "./types";

/**
 * Directory-tree helpers for the response-output override UI.
 *
 * Backend semantics mirrored here: the rule whose directory is closest
 * to the `.http` file wins; a folder without its own override inherits
 * the nearest ancestor override; the default output directory is the
 * lowest-priority fallback. Rule directories may be absolute or relative
 * to a mounted workspace root; the tree stores absolute paths when the
 * user edits a row.
 */

/** One directory in the indexed tree. */
export interface DirIndexEntry {
  node: WorkspaceNode;
  /** Normalized key of the parent directory; `null` for roots. */
  parentKey: string | null;
  depth: number;
}

export type DirIndex = Map<string, DirIndexEntry>;

/** Index every directory node by its normalized path. */
export function indexWorkspaceDirs(dirs: WorkspaceNode[]): DirIndex {
  const index: DirIndex = new Map();
  const walk = (
    nodes: WorkspaceNode[],
    parentKey: string | null,
    depth: number,
  ) => {
    for (const node of nodes) {
      if (!node.is_dir) continue;
      const key = normalizePath(node.path);
      index.set(key, { node, parentKey, depth });
      if (node.children?.length) walk(node.children, key, depth + 1);
    }
  };
  walk(dirs, null, 0);
  return index;
}

/** Trim + drop one surrounding quote pair, matching the backend. */
export function trimConfigValue(raw: string): string {
  let text = raw.trim();
  if (text.length >= 2 && text.startsWith('"') && text.endsWith('"')) {
    text = text.slice(1, -1).trim();
  }
  return text;
}

/** Windows drive / UNC or POSIX root. */
function isAbsoluteConfigPath(path: string): boolean {
  return /^(?:[a-zA-Z]:[\\/]|[\\/]{2}|\/)/.test(path);
}

function joinUnderRoot(root: string, dir: string): string {
  const base = root.replace(/[\\/]+$/, "");
  return `${base}/${dir}`;
}

/**
 * Node keys a rule applies to. An absolute rule dir matches one tree
 * node; a relative dir is resolved under every mounted root. Rules that
 * match no listed directory are "unmanaged" and preserved verbatim.
 */
export function ruleTargetKeys(
  rule: OutputRule,
  roots: string[],
  index: DirIndex,
): string[] {
  const dir = trimConfigValue(rule.dir);
  if (dir === "") return [];
  const candidates = isAbsoluteConfigPath(dir)
    ? [dir]
    : roots.map((root) => joinUnderRoot(root, dir));
  const keys: string[] = [];
  for (const candidate of candidates) {
    const key = normalizePath(candidate);
    if (index.has(key) && !keys.includes(key)) keys.push(key);
  }
  return keys;
}

export interface OutputRuleAnalysis {
  /** Node key → its own (explicit) output path, from the first rule. */
  explicit: Map<string, string>;
  /** Node key → index of the rule that supplied `explicit`. */
  explicitRule: Map<string, number>;
  /** Rule index → node keys it targets. */
  targets: string[][];
}

/**
 * Precompute explicit overrides per tree node. Rules with an empty
 * output path mean "inherit" and are ignored (the backend does the
 * same), as are rules that match no listed directory.
 */
export function analyzeOutputRules(
  rules: OutputRule[],
  roots: string[],
  index: DirIndex,
): OutputRuleAnalysis {
  const explicit = new Map<string, string>();
  const explicitRule = new Map<string, number>();
  const targets = rules.map((rule) => ruleTargetKeys(rule, roots, index));
  rules.forEach((rule, ruleIndex) => {
    if (trimConfigValue(rule.path) === "") return;
    for (const key of targets[ruleIndex]) {
      if (!explicit.has(key)) {
        explicit.set(key, rule.path);
        explicitRule.set(key, ruleIndex);
      }
    }
  });
  return { explicit, explicitRule, targets };
}

/**
 * Effective output path for a node: nearest explicit ancestor, then the
 * default. An empty result means "beside the .http file".
 */
export function effectiveOutputPath(
  analysis: OutputRuleAnalysis,
  index: DirIndex,
  defaultDir: string,
  nodeKey: string,
): string {
  let key: string | null = nodeKey;
  while (key !== null) {
    const own = analysis.explicit.get(key);
    if (own !== undefined) return own;
    key = index.get(key)?.parentKey ?? null;
  }
  return trimConfigValue(defaultDir);
}

/**
 * Set (`value` non-empty) or clear (`value` empty) one folder's own
 * override. Rules that also cover other folders — typically a relative
 * dir applying under several roots — are converted to per-folder
 * absolute rules for those other folders, so editing one row never
 * silently changes another. Unmanaged rules are preserved.
 */
export function updateNodeOverride(
  rules: OutputRule[],
  roots: string[],
  index: DirIndex,
  nodePath: string,
  value: string,
): OutputRule[] {
  const key = normalizePath(nodePath);
  const entry = index.get(key);
  if (!entry) return rules;
  const targets = rules.map((rule) => ruleTargetKeys(rule, roots, index));

  const next: OutputRule[] = [];
  rules.forEach((rule, ruleIndex) => {
    if (!targets[ruleIndex].includes(key)) {
      next.push(rule);
      return;
    }
    // Keep this rule's effect on its other target folders, rewritten as
    // absolute per-node rules. Empty-path rules are ignored everywhere.
    if (trimConfigValue(rule.path) === "") return;
    for (const otherKey of targets[ruleIndex]) {
      if (otherKey === key) continue;
      const other = index.get(otherKey);
      if (other) next.push({ dir: other.node.path, path: rule.path });
    }
  });

  const trimmed = value.trim();
  if (trimmed !== "") {
    next.push({ dir: entry.node.path, path: trimmed });
  }
  return next;
}
