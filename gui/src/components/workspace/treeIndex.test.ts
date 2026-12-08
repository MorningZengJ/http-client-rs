import { describe, expect, it } from "vitest";

import type { WorkspaceNode } from "../../types";
import { buildWorkspaceIndex } from "./treeIndex";

function node(path: string, isDir = true, children?: WorkspaceNode[]): WorkspaceNode {
  return { path, name: path.split(/[\\/]/).pop() ?? path, is_dir: isDir, children };
}

describe("buildWorkspaceIndex", () => {
  it("indexes nested roots, missing mounts and file counts in one pass", () => {
    const tree = [
      node("C:\\ws", true, [
        node("C:\\ws\\a", true, [
          node("C:\\ws\\a\\x.http", false),
          node("C:\\ws\\a\\y.http", false),
        ]),
        node("C:\\ws\\b.http", false),
      ]),
    ];
    const index = buildWorkspaceIndex(
      tree,
      ["C:\\ws", "C:\\gone"],
      new Set(["C:\\ws", "C:\\ws\\a"]),
    );
    expect(index.byPath.get("C:\\ws\\a\\x.http")?.is_dir).toBe(false);
    expect(index.fileCount).toBe(3);
    expect(index.rootPairs[1].node).toBeNull();
    expect(index.rows.map((row) => (row.kind === "missing" ? row.path : row.node.path))).toEqual([
      "C:\\ws",
      "C:\\ws\\a",
      "C:\\ws\\a\\x.http",
      "C:\\ws\\a\\y.http",
      "C:\\ws\\b.http",
      "C:\\gone",
    ]);
    expect(index.flatIndex.get("C:\\ws\\b.http")).toBe(4);
  });

  it("handles a 1000-node tree without duplicate rows", () => {
    const children = Array.from({ length: 1000 }, (_, i) => node(`C:\\ws\\f${i}.http`, false));
    const index = buildWorkspaceIndex(
      [node("C:\\ws", true, children)],
      ["C:\\ws"],
      new Set(["C:\\ws"]),
    );
    expect(index.rows).toHaveLength(1001);
    expect(
      new Set(index.rows.map((row) => (row.kind === "missing" ? row.path : row.node.path))).size,
    ).toBe(1001);
  });
});
