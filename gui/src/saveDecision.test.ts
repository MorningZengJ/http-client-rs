import { describe, expect, it } from "vitest";

import {
  gateSaveTab,
  isSavedResult,
  mergedTabPatch,
  savedTabPatch,
  type SaveTabView,
} from "./saveDecision";

const tab = (patch: Partial<SaveTabView> = {}): SaveTabView => ({
  dirty: true,
  content: "buffer",
  mergeBase: "base",
  lastDiskContent: "disk",
  ...patch,
});

describe("gateSaveTab", () => {
  it("returns closed for a missing tab", () => {
    expect(gateSaveTab(null, false)).toBe("closed");
  });

  it("returns blocked before inspecting dirty", () => {
    expect(gateSaveTab(tab(), true)).toBe("blocked");
  });

  it("returns clean for an unsaved buffer", () => {
    expect(gateSaveTab(tab({ dirty: false }), false)).toBe("clean");
  });

  it("returns ready for a dirty buffer", () => {
    expect(gateSaveTab(tab({ dirty: true }), false)).toBe("ready");
  });
});

describe("savedTabPatch", () => {
  it("clears dirty when the buffer was not edited during the write", () => {
    expect(savedTabPatch(tab({ content: "buffer" }), "buffer")).toEqual({
      dirty: false,
      mergeBase: "buffer",
      lastDiskContent: "buffer",
    });
  });

  it("keeps dirty when edits landed during the write", () => {
    expect(savedTabPatch(tab({ content: "edited" }), "buffer")).toEqual({
      dirty: true,
      mergeBase: "buffer",
      lastDiskContent: "buffer",
    });
  });
});

describe("mergedTabPatch", () => {
  it("marks the merged buffer clean regardless of the buffer state", () => {
    expect(mergedTabPatch("merged")).toEqual({
      dirty: false,
      mergeBase: "merged",
      lastDiskContent: "merged",
    });
  });
});

describe("isSavedResult", () => {
  it("treats saved and clean as success", () => {
    expect(isSavedResult("saved")).toBe(true);
    expect(isSavedResult("clean")).toBe(true);
  });

  it("treats the remaining outcomes as failures", () => {
    expect(isSavedResult("conflict")).toBe(false);
    expect(isSavedResult("failed")).toBe(false);
    expect(isSavedResult("blocked")).toBe(false);
    expect(isSavedResult("closed")).toBe(false);
  });
});
