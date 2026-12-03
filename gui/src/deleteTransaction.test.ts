import { describe, expect, it } from "vitest";

import {
  affectedTabs,
  dirtyTabsUnder,
  mergeDeletedPaths,
  nextRootsAfterRemoval,
  planDelete,
  restoreRoots,
  restoreSaveTargets,
} from "./deleteTransaction";

describe("planDelete", () => {
  it("collapses nested selections into their topmost ancestor", () => {
    expect(planDelete(["/ws/a", "/ws/a/b", "/ws/a/b/c.http"])).toEqual(["/ws/a"]);
  });

  it("keeps siblings and drops duplicates", () => {
    expect(planDelete(["/ws/a", "/ws/a", "/ws/b"])).toEqual(["/ws/a", "/ws/b"]);
  });
});

describe("affectedTabs", () => {
  it("selects tabs under the delete prefixes", () => {
    const tabs = [{ path: "/ws/a/x.http" }, { path: "/ws/b/y.http" }];
    expect(affectedTabs(tabs, ["/ws/a"])).toEqual(["/ws/a/x.http"]);
  });

  it("returns nothing when no tab is touched", () => {
    expect(affectedTabs([{ path: "/ws/b/y.http" }], ["/ws/a"])).toEqual([]);
  });
});

describe("mergeDeletedPaths", () => {
  it("keeps only the selection paths the IPC did not delete", () => {
    expect(mergeDeletedPaths(["/ws/a", "/ws/b"], ["/ws/a"])).toEqual(["/ws/b"]);
  });

  it("keeps every path when nothing was deleted", () => {
    expect(mergeDeletedPaths(["/ws/a"], [])).toEqual(["/ws/a"]);
  });
});

describe("nextRootsAfterRemoval", () => {
  it("drops roots that the deletion removed", () => {
    expect(nextRootsAfterRemoval(["/ws/a", "/ws/b", "/ws/c"], ["/ws/a"])).toEqual([
      "/ws/b",
      "/ws/c",
    ]);
  });

  it("keeps the roots when nothing was removed", () => {
    expect(nextRootsAfterRemoval(["/ws/a"], [])).toEqual(["/ws/a"]);
  });
});

describe("restoreRoots", () => {
  it("adds restored roots without duplicating existing ones", () => {
    expect(restoreRoots(["/ws/b"], ["/ws/a", "/ws/b"])).toEqual(["/ws/b", "/ws/a"]);
  });
});

describe("dirtyTabsUnder", () => {
  const tabs = [
    { path: "/ws/a/x.http", dirty: true },
    { path: "/ws/a/y.http", dirty: false },
    { path: "/ws/b/z.http", dirty: true },
  ];

  it("selects dirty tabs under the prefix", () => {
    expect(dirtyTabsUnder(tabs, ["/ws/a"])).toEqual(["/ws/a/x.http"]);
  });
});

describe("restoreSaveTargets", () => {
  const tabs = [
    { path: "/ws/a/x.http", dirty: true },
    { path: "/ws/a/y.http", dirty: true },
    { path: "/ws/b/z.http", dirty: true },
  ];

  it("schedules every touched dirty tab when none is blocked", () => {
    expect(restoreSaveTargets(tabs, ["/ws/a"], () => false)).toEqual([
      "/ws/a/x.http",
      "/ws/a/y.http",
    ]);
  });

  it("drops blocked tabs from the rescheduling list", () => {
    expect(restoreSaveTargets(tabs, ["/ws/a"], (path) => path === "/ws/a/y.http")).toEqual([
      "/ws/a/x.http",
    ]);
  });
});
