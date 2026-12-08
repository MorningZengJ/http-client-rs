import { describe, expect, it } from "vitest";
import type { WorkspaceModel, WorkspaceNode } from "react-resizable-panels";

import {
  SETTINGS_TAB_ID,
  buildDefaultModel,
  collectModelTabIds,
  decideCloseInterception,
  displayName,
  fileTabNode,
  findSelectedTab,
  findSelectedTabInTabset,
  findTabsetById,
  hasSettingsTab,
  normalizePersistedModel,
  reconcileModel,
  rootTabsetId,
  settingsTabNode,
  type TabData,
} from "./workspaceModel";

const tabset = (id: string, tabs: string[], selectedId?: string): WorkspaceNode<TabData> => ({
  type: "tabset",
  id,
  tabs: tabs.map((path) => fileTabNode(path)),
  selectedId,
});

const split = (
  id: string,
  orientation: "horizontal" | "vertical",
  children: WorkspaceNode<TabData>[],
): WorkspaceNode<TabData> => ({ type: "split", id, orientation, children });

describe("workspaceModel", () => {
  describe("buildDefaultModel", () => {
    it("builds a single root tabset with the paths and active tab", () => {
      const model = buildDefaultModel(["/a.http", "/b.http"], "/b.http");
      expect(model.version).toBe(1);
      expect(model.root.type).toBe("tabset");
      if (model.root.type !== "tabset") return;
      expect(model.root.tabs.map((tab) => tab.id)).toEqual(["/a.http", "/b.http"]);
      expect(model.root.selectedId).toBe("/b.http");
    });

    it("selects the first tab when the active path isn't among the paths", () => {
      const model = buildDefaultModel(["/a.http"], "/gone.http");
      if (model.root.type !== "tabset") throw new Error("expected tabset");
      expect(model.root.selectedId).toBe("/a.http");
    });

    it("builds an empty root tabset when there are no files", () => {
      const model = buildDefaultModel([], null);
      if (model.root.type !== "tabset") throw new Error("expected tabset");
      expect(model.root.tabs).toEqual([]);
      expect(model.root.selectedId).toBeUndefined();
    });
  });

  describe("normalizePersistedModel", () => {
    it("returns null for a missing or corrupt payload", () => {
      expect(normalizePersistedModel(null, new Set())).toBeNull();
      expect(normalizePersistedModel("not json", new Set())).toBeNull();
      expect(
        normalizePersistedModel(JSON.stringify({ version: 2, root: {} }), new Set()),
      ).toBeNull();
    });

    it("drops file tabs whose path is no longer open", () => {
      const raw = JSON.stringify({
        version: 1,
        root: tabset("root", ["/a.http", "/gone.http"], "/a.http"),
      });
      const model = normalizePersistedModel(raw, new Set(["/a.http"]));
      expect(model).not.toBeNull();
      if (!model) return;
      expect(collectModelTabIds(model)).toEqual(["/a.http"]);
    });

    it("drops the Settings tab (settingsOpen is not persisted)", () => {
      const raw = JSON.stringify({
        version: 1,
        root: {
          type: "tabset",
          id: "root",
          tabs: [fileTabNode("/a.http"), settingsTabNode("Settings")],
          selectedId: "/a.http",
        },
      });
      const model = normalizePersistedModel(raw, new Set(["/a.http"]));
      expect(model).not.toBeNull();
      if (!model) return;
      expect(hasSettingsTab(model)).toBe(false);
      expect(collectModelTabIds(model)).toEqual(["/a.http"]);
    });

    it("folds an empty tabset out of a split", () => {
      const raw = JSON.stringify({
        version: 1,
        root: split("s1", "horizontal", [tabset("empty", []), tabset("a", ["/a.http"], "/a.http")]),
      });
      const model = normalizePersistedModel(raw, new Set(["/a.http"]));
      expect(model).not.toBeNull();
      if (!model) return;
      expect(model.root.type).toBe("tabset");
      if (model.root.type !== "tabset") return;
      expect(model.root.id).toBe("a");
      expect(collectModelTabIds(model)).toEqual(["/a.http"]);
    });

    it("keeps a split of two live tabsets", () => {
      const raw = JSON.stringify({
        version: 1,
        root: split("s1", "horizontal", [
          tabset("a", ["/a.http"], "/a.http"),
          tabset("b", ["/b.http"], "/b.http"),
        ]),
      });
      const model = normalizePersistedModel(raw, new Set(["/a.http", "/b.http"]));
      expect(model).not.toBeNull();
      if (!model) return;
      expect(model.root.type).toBe("split");
      if (model.root.type !== "split") return;
      expect(collectModelTabIds(model)).toEqual(["/a.http", "/b.http"]);
    });
  });

  describe("model traversal", () => {
    const nested: WorkspaceModel<TabData> = {
      version: 1,
      root: split("s1", "horizontal", [
        tabset("a", ["/a.http"], "/a.http"),
        split("s2", "vertical", [
          tabset("b", ["/b.http"], "/b.http"),
          tabset("c", ["/c.http"], "/c.http"),
        ]),
      ]),
    };

    it("collects tab ids in traversal order", () => {
      expect(collectModelTabIds(nested)).toEqual(["/a.http", "/b.http", "/c.http"]);
    });

    it("finds the selected tab of the active tabset", () => {
      expect(findSelectedTab(nested, "c")?.id).toBe("/c.http");
      expect(findSelectedTab(nested, null)?.id).toBe("/a.http");
      expect(findSelectedTab(nested, "missing")?.id).toBe("/a.http");
    });

    it("finds a tabset inside a floating window", () => {
      const withFloating: WorkspaceModel<TabData> = {
        ...nested,
        floating: [
          {
            type: "tabset",
            id: "f1",
            tabs: [fileTabNode("/f.http")],
            selectedId: "/f.http",
            x: 10,
            y: 10,
            width: 320,
            height: 240,
          },
        ],
      };
      expect(findTabsetById(withFloating, "f1")?.id).toBe("f1");
      expect(findSelectedTab(withFloating, "f1")?.id).toBe("/f.http");
    });

    it("reads one pane's selected tab without falling back", () => {
      expect(findSelectedTabInTabset(nested, "c")?.id).toBe("/c.http");
      expect(findSelectedTabInTabset(nested, "missing")).toBeNull();
      const empty: WorkspaceModel<TabData> = {
        version: 1,
        root: tabset("empty", []),
      };
      expect(findSelectedTabInTabset(empty, "empty")).toBeNull();
    });

    it("detects the Settings tab and the root tabset", () => {
      const withSettings: WorkspaceModel<TabData> = {
        version: 1,
        root: {
          type: "tabset",
          id: "root",
          tabs: [fileTabNode("/a.http"), settingsTabNode("Settings")],
          selectedId: SETTINGS_TAB_ID,
        },
      };
      expect(hasSettingsTab(withSettings)).toBe(true);
      expect(rootTabsetId(nested)).toBe("a");
    });
  });

  describe("decideCloseInterception", () => {
    it("routes a file close to the store's close flow", () => {
      const decision = decideCloseInterception([fileTabNode("/a.http")]);
      expect(decision.block).toBe(true);
      expect(decision.route).toEqual([{ kind: "file", path: "/a.http" }]);
    });

    it("routes the Settings tab to requestCloseSettings", () => {
      const decision = decideCloseInterception([settingsTabNode("Settings")]);
      expect(decision.block).toBe(true);
      expect(decision.route).toEqual([{ kind: "settings" }]);
    });

    it("mixes file and settings tabs in one close", () => {
      const decision = decideCloseInterception([
        fileTabNode("/a.http"),
        settingsTabNode("Settings"),
      ]);
      expect(decision.block).toBe(true);
      expect(decision.route).toEqual([{ kind: "file", path: "/a.http" }, { kind: "settings" }]);
    });

    it("does not block when there is nothing to close", () => {
      const decision = decideCloseInterception([]);
      expect(decision.block).toBe(false);
      expect(decision.route).toEqual([]);
    });
  });

  describe("reconcileModel", () => {
    it("adds session files the model is missing to the root tabset", () => {
      const model = buildDefaultModel(["/a.http"], "/a.http");
      const next = reconcileModel(model, ["/a.http", "/b.http", "/c.http"]);
      if (next.root.type !== "tabset") throw new Error("expected tabset");
      expect(next.root.tabs.map((tab) => tab.id)).toEqual(["/a.http", "/b.http", "/c.http"]);
    });

    it("is a no-op when every file is already placed", () => {
      const model = buildDefaultModel(["/a.http"], "/a.http");
      expect(reconcileModel(model, ["/a.http"])).toBe(model);
    });

    it("reconciles through a split into the root tabset only", () => {
      const model = {
        version: 1,
        root: split("s1", "horizontal", [
          tabset("root", ["/a.http"], "/a.http"),
          tabset("right", [], undefined),
        ]),
      } as WorkspaceModel<TabData>;
      const next = reconcileModel(model, ["/a.http", "/b.http"]);
      if (next.root.type !== "split") throw new Error("expected split");
      const left = next.root.children[0];
      const right = next.root.children[1];
      if (left.type !== "tabset" || right.type !== "tabset") throw new Error("expected tabsets");
      expect(left.tabs.map((tab) => tab.id)).toEqual(["/a.http", "/b.http"]);
      expect(left.selectedId).toBe("/a.http");
      expect(right.tabs).toEqual([]);
    });
  });

  describe("edge cases", () => {
    it("keeps extension-only names and traverses floating windows", () => {
      expect(displayName("a.http")).toBe("a");
      expect(displayName(".env")).toBe(".env");

      const model = {
        version: 1,
        root: split("s1", "horizontal", [
          tabset("a", ["/a.http"], "/a.http"),
          tabset("b", ["/b.http"], "/b.http"),
        ]),
        floating: [
          {
            ...tabset("f", ["/f.http"], "/f.http"),
            x: 0,
            y: 0,
            width: 100,
            height: 100,
          },
        ],
      } as unknown as WorkspaceModel<TabData>;
      expect(collectModelTabIds(model).sort()).toEqual(["/a.http", "/b.http", "/f.http"]);
    });
  });
});
