import { beforeEach, describe, expect, it, vi } from "vitest";

import type { ScriptConsoleEntry } from "../../consolePayload";

const { layout, toggleTool } = vi.hoisted(() => ({
  layout: { visible: { console: false } },
  toggleTool: vi.fn(),
}));

vi.mock("../../layout", () => ({
  useLayout: {
    getState: () => ({ visible: layout.visible, toggleTool }),
  },
}));

import { createConsoleSlice } from "./console";

function harness() {
  const state: Record<string, unknown> = {};
  const set = (patch: Record<string, unknown>) => Object.assign(state, patch);
  const get = () => state as never;
  const slice = createConsoleSlice(set as never, get as never, {} as never);
  Object.assign(state, slice);
  return { state: state as Record<string, any>, slice };
}

function entry(title = "run"): ScriptConsoleEntry {
  return { title, ranAt: 1, logs: [], traces: [], error: null, durationMs: null };
}

beforeEach(() => {
  layout.visible.console = false;
  toggleTool.mockReset();
});

describe("console slice", () => {
  it("appends an entry and reveals a hidden console", () => {
    const { state, slice } = harness();

    slice.openScriptConsole(entry("first"));

    expect(state.scriptConsole).toHaveLength(1);
    expect(state.scriptConsole[0].title).toBe("first");
    expect(state.scriptConsoleUnread).toBe(false);
    expect(toggleTool).toHaveBeenCalledWith("console");
  });

  it("does not reveal the console for a background append", () => {
    const { state, slice } = harness();

    slice.setScriptConsole(entry("bg"));

    expect(state.scriptConsole).toHaveLength(1);
    expect(state.scriptConsoleUnread).toBe(true);
    expect(toggleTool).not.toHaveBeenCalled();
  });

  it("does not flag a background append when the console is visible", () => {
    const { state, slice } = harness();
    layout.visible.console = true;

    slice.setScriptConsole(entry("bg"));

    expect(state.scriptConsoleUnread).toBe(false);
  });

  it("keeps entries newest-last across appends", () => {
    const { state, slice } = harness();
    slice.openScriptConsole(entry("one"));
    slice.openScriptConsole(entry("two"));

    expect(state.scriptConsole.map((item: ScriptConsoleEntry) => item.title)).toEqual([
      "one",
      "two",
    ]);
  });

  it("clears entries and the unread flag", () => {
    const { state, slice } = harness();
    slice.setScriptConsole(entry());
    expect(state.scriptConsoleUnread).toBe(true);

    slice.clearScriptConsole();
    expect(state.scriptConsole).toEqual([]);
    expect(state.scriptConsoleUnread).toBe(false);
  });

  it("only clears the read flag when it is set", () => {
    const { state, slice } = harness();
    state.scriptConsoleUnread = false;

    slice.markScriptConsoleRead();
    expect(state.scriptConsoleUnread).toBe(false);
  });

  it("clears the unread flag when marked read", () => {
    const { state, slice } = harness();
    slice.setScriptConsole(entry());
    expect(state.scriptConsoleUnread).toBe(true);

    slice.markScriptConsoleRead();
    expect(state.scriptConsoleUnread).toBe(false);
  });
});
