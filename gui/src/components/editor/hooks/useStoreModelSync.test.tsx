// @vitest-environment jsdom
import { renderHook } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { modelUriForPath } from "../../../editor/modelUri";
import { syncModelContent, useStoreModelSync } from "./useStoreModelSync";

const PATH = "C:\\ws\\a.http";
const OTHER = "C:\\ws\\b.http";

interface FakeModel {
  uri: { toString: () => string };
  value: string;
  getValue: () => string;
  getFullModelRange: () => unknown;
}

function fakeModel(path: string, value: string): FakeModel {
  return {
    uri: { toString: () => modelUriForPath(path) },
    value,
    getValue() {
      return this.value;
    },
    getFullModelRange: () => ({ startLineNumber: 1, startColumn: 1, endLineNumber: 99 }),
  };
}

function fakeEditor(model: FakeModel) {
  const listeners = new Set<() => void>();
  return {
    model,
    position: { lineNumber: 3, column: 2 },
    scrollTop: 40,
    edits: [] as { range: unknown; text: string }[],
    undoStops: 0,
    getModel() {
      return this.model;
    },
    setModel(next: FakeModel) {
      this.model = next;
    },
    getPosition() {
      return this.position;
    },
    setPosition(position: { lineNumber: number; column: number }) {
      this.position = position;
    },
    getScrollTop() {
      return this.scrollTop;
    },
    setScrollTop(scrollTop: number) {
      this.scrollTop = scrollTop;
    },
    executeEdits(_source: string, edits: { range: unknown; text: string }[]) {
      this.edits.push(...edits);
      this.model.value = edits[0].text;
    },
    pushUndoStop() {
      this.undoStops += 1;
    },
    onDidChangeModel(listener: () => void) {
      listeners.add(listener);
      return {
        dispose: () => {
          listeners.delete(listener);
        },
      };
    },
    fireModelChange() {
      for (const listener of [...listeners]) listener();
    },
  };
}

type Editor = Parameters<typeof syncModelContent>[0];
const asEditor = (editor: ReturnType<typeof fakeEditor>) => editor as unknown as Editor;

describe("syncModelContent", () => {
  it("writes stale content into the matching model and keeps cursor and scroll", () => {
    const model = fakeModel(PATH, "old");
    const editor = fakeEditor(model);

    expect(syncModelContent(asEditor(editor), PATH, "new")).toBe(true);

    expect(model.value).toBe("new");
    expect(editor.edits).toHaveLength(1);
    expect(editor.undoStops).toBe(1);
    expect(editor.position).toEqual({ lineNumber: 3, column: 2 });
    expect(editor.scrollTop).toBe(40);
  });

  it("is a no-op when the model already matches the store", () => {
    const model = fakeModel(PATH, "same");
    const editor = fakeEditor(model);

    expect(syncModelContent(asEditor(editor), PATH, "same")).toBe(false);
    expect(editor.edits).toHaveLength(0);
  });

  it("never writes into a model that belongs to another path", () => {
    const model = fakeModel(OTHER, "other");
    const editor = fakeEditor(model);

    expect(syncModelContent(asEditor(editor), PATH, "new")).toBe(false);
    expect(model.value).toBe("other");
    expect(editor.edits).toHaveLength(0);
  });
});

describe("useStoreModelSync", () => {
  it("syncs a stale model once the editor is ready", () => {
    const model = fakeModel(PATH, "old");
    const editor = fakeEditor(model);
    const editorRef = { current: asEditor(editor) };

    const { rerender } = renderHook(
      ({ ready }) => useStoreModelSync(PATH, "new", editorRef, ready),
      { initialProps: { ready: false } },
    );
    expect(model.value).toBe("old");

    rerender({ ready: true });
    expect(model.value).toBe("new");
  });

  it("syncs after Monaco swaps in a reused model", () => {
    const stale = fakeModel(PATH, "old");
    const editor = fakeEditor(fakeModel(OTHER, "other"));
    const editorRef = { current: asEditor(editor) };

    renderHook(() => useStoreModelSync(PATH, "new", editorRef, true));
    expect(stale.value).toBe("old");

    // The <Editor path> effect swaps the model after the layout effect.
    editor.setModel(stale);
    editor.fireModelChange();

    expect(stale.value).toBe("new");
    expect(editor.edits).toHaveLength(1);
  });

  it("stops listening for model swaps after unmount", () => {
    const model = fakeModel(PATH, "old");
    const editor = fakeEditor(fakeModel(OTHER, "other"));
    const editorRef = { current: asEditor(editor) };

    const { unmount } = renderHook(() => useStoreModelSync(PATH, "new", editorRef, true));
    unmount();

    editor.setModel(model);
    editor.fireModelChange();
    expect(model.value).toBe("old");
  });
});
