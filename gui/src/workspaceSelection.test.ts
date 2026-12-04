import { describe, expect, it } from "vitest";
import {
  ancestorDirectories,
  collapseSelection,
  flattenRoots,
  flattenVisible,
  indexNodes,
  pathsTouchedBy,
  rangePaths,
  rootEntries,
  topmostPaths,
} from "./workspaceSelection";
import type { WorkspaceNode } from "./types";

function file(path: string): WorkspaceNode {
  return {
    path,
    name: path.split(/[\\/]/).pop() ?? path,
    is_dir: false,
  };
}

function dir(path: string, children: WorkspaceNode[]): WorkspaceNode {
  return {
    path,
    name: path.split(/[\\/]/).pop() ?? path,
    is_dir: true,
    children,
  };
}

const tree: WorkspaceNode[] = [
  dir("C:/ws", [
    file("C:/ws/a.http"),
    dir("C:/ws/sub", [
      file("C:/ws/sub/c.rest"),
      dir("C:/ws/sub/deep", [file("C:/ws/sub/deep/d.http")]),
    ]),
    file("C:/ws/b.http"),
  ]),
];

describe("flattenVisible", () => {
  it("only descends into expanded directories", () => {
    const flat = flattenVisible(tree, new Set(["C:/ws"]));
    expect(flat.map((node) => node.path)).toEqual([
      "C:/ws",
      "C:/ws/a.http",
      "C:/ws/sub",
      "C:/ws/b.http",
    ]);
    expect(flat[2].depth).toBe(1);
  });

  it("includes children of every expanded directory", () => {
    const flat = flattenVisible(tree, new Set(["C:/ws", "C:/ws/sub", "C:/ws/sub/deep"]));
    expect(flat.map((node) => node.path)).toEqual([
      "C:/ws",
      "C:/ws/a.http",
      "C:/ws/sub",
      "C:/ws/sub/c.rest",
      "C:/ws/sub/deep",
      "C:/ws/sub/deep/d.http",
      "C:/ws/b.http",
    ]);
  });
});

describe("flattenRoots", () => {
  const pairs = rootEntries(["C:/ws", "C:/missing"], tree);

  it("keeps missing mounts in render order", () => {
    const rows = flattenRoots(pairs, new Set(["C:/ws"]));
    expect(
      rows.map((row) => (row.kind === "missing" ? `missing:${row.path}` : row.node.path)),
    ).toEqual(["C:/ws", "C:/ws/a.http", "C:/ws/sub", "C:/ws/b.http", "missing:C:/missing"]);
  });

  it("only descends into expanded directories", () => {
    const rows = flattenRoots(pairs, new Set(["C:/ws", "C:/ws/sub"]));
    expect(rows.map((row) => (row.kind === "node" ? row.node.path : row.path))).toEqual([
      "C:/ws",
      "C:/ws/a.http",
      "C:/ws/sub",
      "C:/ws/sub/c.rest",
      "C:/ws/sub/deep",
      "C:/ws/b.http",
      "C:/missing",
    ]);
    const sub = rows.find((row) => row.kind === "node" && row.node.path === "C:/ws/sub");
    expect(sub?.kind === "node" && sub.depth).toBe(1);
  });
});

describe("rangePaths", () => {
  const flat = flattenVisible(tree, new Set(["C:/ws", "C:/ws/sub"]));

  it("selects inclusively in either direction", () => {
    expect(rangePaths(flat, "C:/ws/a.http", "C:/ws/sub")).toEqual(["C:/ws/a.http", "C:/ws/sub"]);
    expect(rangePaths(flat, "C:/ws/sub", "C:/ws/a.http")).toEqual(["C:/ws/a.http", "C:/ws/sub"]);
  });

  it("returns null when an endpoint is hidden or gone", () => {
    expect(rangePaths(flat, "C:/ws/sub/deep/d.http", "C:/ws/b.http")).toBeNull();
    expect(rangePaths(flat, "C:/ws/missing", "C:/ws/b.http")).toBeNull();
  });
});

describe("topmostPaths", () => {
  it("drops selected descendants of a selected folder", () => {
    expect(topmostPaths(["C:/ws/a.http", "C:/ws", "C:/ws/sub/c.rest", "C:/other"])).toEqual([
      "C:/ws",
      "C:/other",
    ]);
  });

  it("deduplicates with Windows path semantics", () => {
    expect(topmostPaths(["C:\\WS\\a.http", "c:/ws/A.HTTP"])).toEqual(["C:\\WS\\a.http"]);
  });
});

describe("indexNodes", () => {
  it("includes collapsed subtrees", () => {
    const nodes = indexNodes(tree);
    expect(nodes.has("C:/ws/sub/deep/d.http")).toBe(true);
    expect(nodes.get("C:/ws/sub")?.is_dir).toBe(true);
  });
});

describe("ancestorDirectories", () => {
  it("returns every ancestor from root to parent", () => {
    expect(ancestorDirectories(tree, "C:/ws/sub/deep/d.http")).toEqual([
      "C:/ws",
      "C:/ws/sub",
      "C:/ws/sub/deep",
    ]);
  });

  it("matches Windows paths regardless of case and separators", () => {
    expect(ancestorDirectories(tree, "c:\\WS\\SUB\\C.REST")).toEqual(["C:/ws", "C:/ws/sub"]);
  });

  it("returns [] for a top-level file and for the target directory itself", () => {
    expect(ancestorDirectories([file("C:/a.http")], "C:/a.http")).toEqual([]);
    expect(ancestorDirectories(tree, "C:/ws")).toEqual([]);
  });

  it("returns null when the target is not in the tree", () => {
    expect(ancestorDirectories(tree, "C:/missing/file.http")).toBeNull();
  });
});

describe("rootEntries", () => {
  it("preserves mount order and flags missing roots", () => {
    const entries = rootEntries(["C:/ws", "C:/missing", "c:\\WS"], tree);
    expect(entries.map((entry) => entry.root)).toEqual(["C:/ws", "C:/missing", "c:\\WS"]);
    expect(entries[0].node?.path).toBe("C:/ws");
    expect(entries[1].node).toBeNull();
    expect(entries[2].node?.path).toBe("C:/ws");
  });
});

describe("pathsTouchedBy", () => {
  it("matches every tab under a selected folder or file", () => {
    expect(
      pathsTouchedBy(
        ["C:/ws/a.http", "C:/ws/sub/c.rest", "C:/ws2/b.http", "C:/ws/a.http2"],
        ["C:/ws/a.http", "C:/ws/sub"],
      ),
    ).toEqual(["C:/ws/a.http", "C:/ws/sub/c.rest"]);
  });
});

describe("collapseSelection", () => {
  it("collapses to the single opened file that exists in the tree", () => {
    const result = collapseSelection("C:/ws/a.http", true);
    expect([...result.selected]).toEqual(["C:/ws/a.http"]);
    expect(result.anchor).toBe("C:/ws/a.http");
  });

  it("clears the selection when the opened file isn't in the tree", () => {
    const result = collapseSelection("C:/elsewhere/x.http", false);
    expect(result.selected.size).toBe(0);
    expect(result.anchor).toBeNull();
  });
});
