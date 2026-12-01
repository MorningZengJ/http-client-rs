import { describe, expect, it } from "vitest";
import {
  bindingFromEvent,
  formatBinding,
  isBindableBinding,
  matchesBinding,
  normalizeBinding,
  parseBinding,
} from "./shortcuts";

/** Minimal KeyboardEvent stand-in for the pure matcher. */
function keyEvent(init: {
  key: string;
  code?: string;
  ctrlKey?: boolean;
  altKey?: boolean;
  shiftKey?: boolean;
  metaKey?: boolean;
  isComposing?: boolean;
}): KeyboardEvent {
  return {
    key: init.key,
    code: init.code ?? "",
    ctrlKey: init.ctrlKey ?? false,
    altKey: init.altKey ?? false,
    shiftKey: init.shiftKey ?? false,
    metaKey: init.metaKey ?? false,
    isComposing: init.isComposing ?? false,
  } as KeyboardEvent;
}

describe("formatBinding", () => {
  it("prints modifiers in canonical order with friendly key names", () => {
    expect(formatBinding("ctrl+alt+enter")).toBe("Ctrl + Alt + Enter");
    expect(formatBinding("shift+f3")).toBe("Shift + F3");
    expect(formatBinding("alt+arrowup")).toBe("Alt + Up");
    expect(formatBinding("meta+/")).toBe("Meta + /");
    expect(formatBinding("alt+space")).toBe("Alt + Space");
  });

  it("returns an empty label for empty or keyless bindings", () => {
    expect(formatBinding("")).toBe("");
    expect(formatBinding("ctrl+shift")).toBe("");
  });
});

describe("parseBinding / normalizeBinding", () => {
  it("accepts aliases and reorders modifiers", () => {
    expect(normalizeBinding("Control+Shift+F")).toBe(["ctrl", "shift", "f"].join("+"));
    expect(normalizeBinding("cmd+f")).toBe("meta+f");
    expect(normalizeBinding("meta+ctrl+alt+f")).toBe("ctrl+alt+meta+f");
    expect(normalizeBinding("shift+alt+arrowdown")).toBe(
      "alt+shift+arrowdown",
    );
  });

  it("maps space and named-key aliases", () => {
    expect(parseBinding("alt+space")).toMatchObject({ alt: true, key: "space" });
    expect(parseBinding("ctrl+esc")?.key).toBe("escape");
    expect(parseBinding("shift+return")?.key).toBe("enter");
  });

  it("returns null/empty for modifier-only input", () => {
    expect(parseBinding("ctrl+shift")).toBeNull();
    expect(normalizeBinding("ctrl+shift")).toBe("");
    expect(normalizeBinding("")).toBe("");
  });
});

describe("bindingFromEvent", () => {
  it("records a canonical binding", () => {
    const event = keyEvent({
      key: "F",
      code: "KeyF",
      ctrlKey: true,
      shiftKey: true,
      altKey: true,
    });
    expect(bindingFromEvent(event)).toBe("ctrl+alt+shift+f");
  });

  it("normalizes space and ignores modifier-only presses", () => {
    expect(bindingFromEvent(keyEvent({ key: " " }))).toBe("space");
    expect(bindingFromEvent(keyEvent({ key: "Control", ctrlKey: true }))).toBeNull();
    expect(bindingFromEvent(keyEvent({ key: "Alt", altKey: true }))).toBeNull();
  });

  it("records the physical digit/slash when Alt changes the character", () => {
    expect(
      bindingFromEvent(
        keyEvent({ key: "¡", code: "Digit1", altKey: true }),
      ),
    ).toBe("alt+1");
    expect(
      bindingFromEvent(
        keyEvent({ key: "!", code: "Digit1", altKey: true, shiftKey: true }),
      ),
    ).toBe("alt+shift+1");
    // Letters keep character semantics (AZERTY KeyA yields "q").
    expect(
      bindingFromEvent(keyEvent({ key: "q", code: "KeyA", altKey: true })),
    ).toBe("alt+q");
  });
});

describe("matchesBinding", () => {
  it("requires exact modifiers", () => {
    expect(
      matchesBinding(keyEvent({ key: "Enter", ctrlKey: true }), "ctrl+enter"),
    ).toBe(true);
    expect(
      matchesBinding(
        keyEvent({ key: "Enter", ctrlKey: true, shiftKey: true }),
        "ctrl+enter",
      ),
    ).toBe(false);
    expect(matchesBinding(keyEvent({ key: "Enter" }), "ctrl+enter")).toBe(false);
  });

  it("never matches empty bindings or IME composition", () => {
    expect(matchesBinding(keyEvent({ key: "Enter" }), "")).toBe(false);
    expect(
      matchesBinding(
        keyEvent({ key: "Enter", ctrlKey: true, isComposing: true }),
        "ctrl+enter",
      ),
    ).toBe(false);
  });

  it("falls back to the physical digit/slash key for layout variants", () => {
    // macOS Option+1 reports event.key "¡".
    expect(
      matchesBinding(
        keyEvent({ key: "¡", code: "Digit1", altKey: true }),
        "alt+1",
      ),
    ).toBe(true);
    // Alt+/ on layouts where the character is not "/".
    expect(
      matchesBinding(
        keyEvent({ key: "÷", code: "Slash", altKey: true }),
        "alt+/",
      ),
    ).toBe(true);
    // Letters keep character semantics (AZERTY KeyA yields "q").
    expect(
      matchesBinding(
        keyEvent({ key: "q", code: "KeyA", altKey: true }),
        "alt+a",
      ),
    ).toBe(false);
  });
});

describe("isBindableBinding", () => {
  it("accepts modified chords and function keys", () => {
    expect(isBindableBinding("ctrl+s")).toBe(true);
    expect(isBindableBinding("alt+1")).toBe(true);
    expect(isBindableBinding("meta+shift+z")).toBe(true);
    expect(isBindableBinding("f3")).toBe(true);
    expect(isBindableBinding("shift+f3")).toBe(true);
  });

  it("rejects bare typing keys and focus/dialog keys", () => {
    expect(isBindableBinding("a")).toBe(false);
    expect(isBindableBinding("shift+a")).toBe(false);
    expect(isBindableBinding("enter")).toBe(false);
    expect(isBindableBinding("tab")).toBe(false);
    expect(isBindableBinding("ctrl+tab")).toBe(false);
    expect(isBindableBinding("escape")).toBe(false);
    expect(isBindableBinding("ctrl+shift")).toBe(false);
    expect(isBindableBinding("")).toBe(false);
  });
});
