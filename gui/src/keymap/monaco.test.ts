import { describe, expect, it } from "vitest";
import type * as Monaco from "monaco-editor";
import { bindingToMonacoKeybinding, installMonacoShadowRules } from "./monaco";

/**
 * The encoder only reads the KeyMod/KeyCode tables, so a minimal fake
 * with Monaco's real numeric constants keeps this test free of the
 * editor bundle (no DOM/worker setup in vitest).
 */
const fakeMonaco = {
  KeyMod: { CtrlCmd: 2048, Shift: 1024, Alt: 512, WinCtrl: 256 },
  KeyCode: {
    Enter: 3,
    Space: 10,
    Escape: 9,
    KeyA: 31,
    KeyF: 36,
    KeyG: 37,
    KeyH: 38,
    KeyK: 41,
    KeyS: 49,
    KeyZ: 55,
    Digit1: 22,
    F1: 59,
    F3: 61,
    UpArrow: 16,
    DownArrow: 18,
    Slash: 90,
  },
} as unknown as typeof Monaco;

describe("bindingToMonacoKeybinding", () => {
  it("maps ctrl to CtrlCmd on Windows/Linux and to the physical Control bit on macOS", () => {
    expect(bindingToMonacoKeybinding(fakeMonaco, "ctrl+enter", "windows")).toBe(
      2048 | 3,
    );
    expect(
      bindingToMonacoKeybinding(fakeMonaco, "ctrl+f", "mac"),
    ).toBe(256 | 36);
  });

  it("maps meta to Cmd on macOS and to WinCtrl elsewhere", () => {
    expect(bindingToMonacoKeybinding(fakeMonaco, "meta+f", "mac")).toBe(
      2048 | 36,
    );
    expect(
      bindingToMonacoKeybinding(fakeMonaco, "meta+f", "windows"),
    ).toBe(256 | 36);
  });

  it("combines alt/shift and named or symbol keys", () => {
    expect(
      bindingToMonacoKeybinding(fakeMonaco, "shift+alt+arrowdown", "windows"),
    ).toBe(1024 | 512 | 18);
    expect(
      bindingToMonacoKeybinding(
        fakeMonaco,
        ["ctrl", "shift", "z"].join("+"),
        "windows",
      ),
    ).toBe(2048 | 1024 | 55);
    expect(bindingToMonacoKeybinding(fakeMonaco, "alt+1", "windows")).toBe(
      512 | 22,
    );
    expect(bindingToMonacoKeybinding(fakeMonaco, "ctrl+/", "windows")).toBe(
      2048 | 90,
    );
  });

  it("supports function keys and rejects unknown keys", () => {
    expect(bindingToMonacoKeybinding(fakeMonaco, "f3", "windows")).toBe(61);
    expect(
      bindingToMonacoKeybinding(fakeMonaco, "ctrl+f25", "windows"),
    ).toBeNull();
    expect(bindingToMonacoKeybinding(fakeMonaco, "", "windows")).toBeNull();
  });
});

describe("installMonacoShadowRules", () => {
  it("registers one scoped no-op rule per native chord", () => {
    const commands: { id: string; run: () => void }[] = [];
    const rules: Monaco.editor.IKeybindingRule[] = [];
    const api = {
      ...fakeMonaco,
      editor: {
        addCommand(descriptor: { id: string; run: () => void }) {
          commands.push(descriptor);
          return { dispose() {} };
        },
        addKeybindingRules(next: Monaco.editor.IKeybindingRule[]) {
          rules.push(...next);
          return { dispose() {} };
        },
      },
    } as unknown as typeof Monaco;
    const editor = {
      getId: () => "42",
    } as unknown as Monaco.editor.IStandaloneCodeEditor;

    const disposable = installMonacoShadowRules(api, editor, "windows");
    expect(disposable).not.toBeNull();
    expect(
      commands.some((command) => command.id === "httpc.shadow.actions.find"),
    ).toBe(true);
    expect(rules.length).toBeGreaterThanOrEqual(12);
    expect(
      rules.every(
        (rule) => rule.when === "editorId == '42' && editorTextFocus",
      ),
    ).toBe(true);
    expect(
      rules.some(
        (rule) =>
          rule.command === "httpc.shadow.actions.find" &&
          rule.keybinding === (2048 | 36),
      ),
    ).toBe(true);
  });
});
