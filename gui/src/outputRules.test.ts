import { describe, expect, it } from "vitest";
import {
  analyzeOutputRules,
  effectiveOutputPath,
  indexWorkspaceDirs,
  ruleTargetKeys,
  updateNodeOverride,
} from "./outputRules";
import { normalizePath } from "./path";
import type { OutputRule, WorkspaceNode } from "./types";

function dir(path: string, children: WorkspaceNode[] = []): WorkspaceNode {
  return {
    path,
    name: path.split(/[\\/]/).pop() ?? path,
    is_dir: true,
    children,
  };
}

const ROOT = "C:/ws";
const tree = [
  dir(ROOT, [
    dir("C:/ws/A", [
      dir("C:/ws/A/AA", [dir("C:/ws/A/AA/deep")]),
    ]),
    dir("C:/ws/B", [dir("C:/ws/B/BB")]),
  ]),
];
const index = indexWorkspaceDirs(tree);
const roots = [ROOT];
const key = normalizePath;

function effective(rules: OutputRule[], nodePath: string, fallback = "D:/default") {
  return effectiveOutputPath(
    analyzeOutputRules(rules, roots, index),
    index,
    fallback,
    key(nodePath),
  );
}

describe("indexWorkspaceDirs / ruleTargetKeys", () => {
  it("indexes every directory with its ancestor chain", () => {
    const entry = index.get(key("C:/ws/A/AA/deep"))!;
    expect(entry.parentKey).toBe(key("C:/ws/A/AA"));
    expect(entry.depth).toBe(3);
    expect(index.get(key(ROOT))?.parentKey).toBeNull();
  });

  it("resolves absolute, relative and quoted rule dirs", () => {
    expect(ruleTargetKeys({ dir: "C:/ws/A", path: "x" }, roots, index)).toEqual([
      key("C:/ws/A"),
    ]);
    expect(ruleTargetKeys({ dir: "A/AA", path: "x" }, roots, index)).toEqual([
      key("C:/ws/A/AA"),
    ]);
    expect(
      ruleTargetKeys({ dir: '"C:/WS/A"', path: "x" }, roots, index),
    ).toEqual([key("C:/ws/A")]);
    expect(ruleTargetKeys({ dir: "nope", path: "x" }, roots, index)).toEqual([]);
    expect(ruleTargetKeys({ dir: "", path: "x" }, roots, index)).toEqual([]);
  });
});

describe("effectiveOutputPath", () => {
  it("falls back to the default (lowest priority)", () => {
    expect(effective([], "C:/ws/A/AA")).toBe("D:/default");
    expect(effective([{ dir: "C:/ws/B", path: "b" }], "C:/ws/A/AA")).toBe(
      "D:/default",
    );
  });

  it("nearest explicit ancestor wins; descendants inherit it", () => {
    const rules: OutputRule[] = [{ dir: "C:/ws/A", path: "a-out" }];
    expect(effective(rules, "C:/ws/A")).toBe("a-out");
    expect(effective(rules, "C:/ws/A/AA")).toBe("a-out");
    expect(effective(rules, "C:/ws/A/AA/deep")).toBe("a-out");
    expect(effective(rules, "C:/ws/B/BB")).toBe("D:/default");
  });

  it("a deeper override beats its parent; clearing it restores inheritance", () => {
    let rules: OutputRule[] = [
      { dir: "C:/ws/A", path: "a-out" },
      { dir: "C:/ws/A/AA", path: "aa-out" },
    ];
    expect(effective(rules, "C:/ws/A/AA/deep")).toBe("aa-out");

    rules = updateNodeOverride(rules, roots, index, "C:/ws/A/AA", "");
    expect(rules).toEqual([{ dir: "C:/ws/A", path: "a-out" }]);
    expect(effective(rules, "C:/ws/A/AA/deep")).toBe("a-out");
  });

  it("ignores empty-path rules (they mean inherit)", () => {
    const analysis = analyzeOutputRules(
      [{ dir: "C:/ws/A/AA", path: "   " }],
      roots,
      index,
    );
    expect(analysis.explicit.size).toBe(0);
    expect(effective([{ dir: "C:/ws/A/AA", path: "" }], "C:/ws/A/AA")).toBe(
      "D:/default",
    );
  });
});

describe("updateNodeOverride", () => {
  it("editing a parent folder updates every inheriting descendant", () => {
    let rules: OutputRule[] = [{ dir: "C:/ws/A", path: "a-out" }];
    rules = updateNodeOverride(rules, roots, index, "C:/ws/A", "a2-out");
    expect(effective(rules, "C:/ws/A/AA/deep")).toBe("a2-out");
    expect(effective(rules, "C:/ws/A/AA")).toBe("a2-out");
  });

  it("keeps unrelated and unmanaged rules intact", () => {
    const rules: OutputRule[] = [
      { dir: "D:/elsewhere", path: "external" },
      { dir: "C:/ws/A", path: "a-out" },
    ];
    const next = updateNodeOverride(rules, roots, index, "C:/ws/A/AA", "aa");
    expect(next).toEqual([
      { dir: "D:/elsewhere", path: "external" },
      { dir: "C:/ws/A", path: "a-out" },
      { dir: "C:/ws/A/AA", path: "aa" },
    ]);
  });

  it("migrates a relative rule to absolute rules when one row is edited", () => {
    let rules: OutputRule[] = [{ dir: "A/AA", path: "rel" }];
    expect(effective(rules, "C:/ws/A/AA")).toBe("rel");

    rules = updateNodeOverride(rules, roots, index, "C:/ws/A/AA", "own");
    expect(rules).toEqual([{ dir: "C:/ws/A/AA", path: "own" }]);
    expect(effective(rules, "C:/ws/A/AA")).toBe("own");
  });

  it("keeps a multi-root relative rule on the other roots", () => {
    const twoRoots = ["C:/ws1", "C:/ws2"];
    const twoTrees = [
      dir("C:/ws1", [dir("C:/ws1/A", [dir("C:/ws1/A/AA")])]),
      dir("C:/ws2", [dir("C:/ws2/A", [dir("C:/ws2/A/AA")])]),
    ];
    const twoIndex = indexWorkspaceDirs(twoTrees);
    const rules: OutputRule[] = [{ dir: "A/AA", path: "rel" }];

    const next = updateNodeOverride(
      rules,
      twoRoots,
      twoIndex,
      "C:/ws1/A/AA",
      "only-first",
    );
    expect(next).toEqual([
      { dir: "C:/ws2/A/AA", path: "rel" },
      { dir: "C:/ws1/A/AA", path: "only-first" },
    ]);
    const analysis = analyzeOutputRules(next, twoRoots, twoIndex);
    expect(
      effectiveOutputPath(analysis, twoIndex, "", key("C:/ws2/A/AA")),
    ).toBe("rel");
    expect(
      effectiveOutputPath(analysis, twoIndex, "", key("C:/ws1/A/AA")),
    ).toBe("only-first");
  });

  it("does nothing for a node that is not in the tree", () => {
    const rules: OutputRule[] = [{ dir: "C:/ws/A", path: "a" }];
    expect(
      updateNodeOverride(rules, roots, index, "C:/outside", "x"),
    ).toBe(rules);
  });
});
