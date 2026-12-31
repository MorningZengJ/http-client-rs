// @vitest-environment jsdom
import { MantineProvider } from "@mantine/core";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const diff = vi.hoisted(() => ({
  props: null as Record<string, unknown> | null,
  models: new Map<string, { dispose: ReturnType<typeof vi.fn> }>(),
  getModel: vi.fn((uri: unknown) => diff.models.get(String(uri)) ?? null),
}));

const monacoMock = {
  Uri: { parse: (value: string) => value },
  editor: { getModel: diff.getModel },
};

vi.mock("@monaco-editor/react", () => ({
  DiffEditor: (props: Record<string, unknown>) => {
    diff.props = props;
    (props.beforeMount as ((monaco: unknown) => void) | undefined)?.(monacoMock);
    return <div data-testid="diff-editor" />;
  },
}));

const store = vi.hoisted(() => {
  const state = {
    conflicts: [] as unknown[],
    resolveConflictReload: vi.fn(async () => {}),
    resolveConflictKeep: vi.fn(),
    resolveConflictClose: vi.fn(),
    applyMergedContent: vi.fn(async () => "applied" as const),
  };
  const useStore = ((selector: (value: typeof state) => unknown) => selector(state)) as unknown as {
    (selector: (value: typeof state) => unknown): unknown;
    getState: () => typeof state;
  };
  useStore.getState = () => state;
  return { state, useStore };
});

vi.mock("../store", () => ({ useStore: store.useStore }));
vi.mock("react-i18next", () => ({
  initReactI18next: { type: "3rdParty", init: vi.fn() },
  useTranslation: () => ({ t: (key: string) => key }),
}));

import { ExternalConflictDialog } from "./ExternalConflictDialog";

const PATH = "C:/ws/a.http";

function makeConflict(overrides: Record<string, unknown> = {}) {
  return {
    path: PATH,
    fileName: "a.http",
    diskContent: "disk",
    bufferContent: "mine",
    baseContent: "base",
    merged: "merged",
    mergeUnavailable: false,
    ...overrides,
  };
}

function renderDialog() {
  return render(
    <MantineProvider>
      <ExternalConflictDialog />
    </MantineProvider>,
  );
}

beforeEach(() => {
  diff.props = null;
  diff.models.clear();
  diff.getModel.mockClear();
  store.state.conflicts = [makeConflict()];
  store.state.applyMergedContent.mockClear().mockResolvedValue("applied");
  store.state.resolveConflictReload.mockClear();
  store.state.resolveConflictKeep.mockClear();
  store.state.resolveConflictClose.mockClear();

  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
  Object.defineProperty(window, "matchMedia", {
    writable: true,
    value: (query: string) => ({
      matches: false,
      media: query,
      onchange: null,
      addListener: vi.fn(),
      removeListener: vi.fn(),
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
      dispatchEvent: vi.fn(),
    }),
  });
  vi.stubGlobal("requestAnimationFrame", (callback: FrameRequestCallback) =>
    window.setTimeout(() => callback(0), 0),
  );
  vi.stubGlobal("cancelAnimationFrame", (id: number) => window.clearTimeout(id));
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

describe("ExternalConflictDialog smart merge preview", () => {
  it("keeps the diff models across unmount and disposes them afterwards", async () => {
    renderDialog();

    fireEvent.click(screen.getByTestId("conflict-smart"));
    expect(diff.props).not.toBeNull();
    expect(diff.props!.keepCurrentOriginalModel).toBe(true);
    expect(diff.props!.keepCurrentModifiedModel).toBe(true);
    const originalPath = diff.props!.originalModelPath as string;
    const modifiedPath = diff.props!.modifiedModelPath as string;
    expect(originalPath).toContain("inmemory://conflict/");
    expect(modifiedPath).toContain("inmemory://conflict/");
    const original = { dispose: vi.fn() };
    const modified = { dispose: vi.fn() };
    diff.models.set(originalPath, original);
    diff.models.set(modifiedPath, modified);

    fireEvent.click(screen.getByTestId("conflict-preview-apply"));
    await waitFor(() =>
      expect(store.state.applyMergedContent).toHaveBeenCalledWith(PATH, "merged"),
    );
    // The editor unmounts when the view returns to the prompt; models are
    // disposed on the next task so the widget is gone first. Wait for the
    // effect to run instead of sleeping a fixed delay: under a loaded CI
    // worker the React commit can land after a 10 ms timer.
    expect(original.dispose).not.toHaveBeenCalled();
    await waitFor(() => expect(original.dispose).toHaveBeenCalledTimes(1));
    expect(modified.dispose).toHaveBeenCalledTimes(1);
    expect(screen.getByTestId("conflict-dialog")).toBeTruthy();
  });
});
