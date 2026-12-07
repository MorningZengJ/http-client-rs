import { describe, expect, it } from "vitest";
import en from "../i18n/en";
import zhCN from "../i18n/zh-CN";
import type { AppSettings } from "../types";
import { isBindableBinding } from "../editor/shortcuts";
import {
  COMMAND_LIST,
  COMMANDS_BY_ID,
  COMMAND_GROUPS,
  LEGACY_BINDING_FIELDS,
  defaultBindingsFor,
  defaultKeymap,
  type CommandId,
} from "./commands";
import {
  conflictingCommandIds,
  keymapConflicts,
  keymapForStorage,
  legacyBindingsFromKeymap,
  matchCommand,
  matchesCommandSearch,
  normalizeBindings,
  resolveKeymap,
} from "./keymap";
import type { OsKind } from "./os";

function lookup(resource: unknown, path: string): unknown {
  return path
    .split(".")
    .reduce<unknown>(
      (value, key) =>
        value && typeof value === "object" ? (value as Record<string, unknown>)[key] : undefined,
      resource,
    );
}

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

const FORMAT_DEFAULT = defaultBindingsFor(COMMANDS_BY_ID.format, "windows")[0];

/** Minimal AppSettings stub: keymap resolution only reads these fields. */
function settings(patch: Partial<AppSettings> = {}): AppSettings {
  return {
    keybindings: {},
    run_request_key: "ctrl+enter",
    run_all_key: "ctrl+alt+enter",
    trigger_suggest_key: "alt+/",
    format_key: FORMAT_DEFAULT,
    ...patch,
  } as AppSettings;
}

describe("command registry", () => {
  it("uses unique, TOML-safe ids and resolvable i18n keys", () => {
    const ids = new Set<string>();
    for (const command of COMMAND_LIST) {
      expect(ids.has(command.id)).toBe(false);
      ids.add(command.id);
      expect(command.id).toMatch(/^[a-z][a-z0-9_]*$/);
      for (const resource of [en, zhCN]) {
        expect(typeof lookup(resource, command.labelKey)).toBe("string");
        expect(typeof lookup(resource, command.descKey)).toBe("string");
      }
    }
    for (const group of COMMAND_GROUPS) {
      expect(typeof lookup(en, group.labelKey)).toBe("string");
      expect(typeof lookup(zhCN, group.labelKey)).toBe("string");
    }
  });

  it("assigns bindable, non-conflicting defaults on every OS", () => {
    for (const os of ["windows", "mac", "linux"] as OsKind[]) {
      const keymap = defaultKeymap(os);
      expect(keymapConflicts(keymap)).toEqual([]);
      for (const command of COMMAND_LIST) {
        for (const binding of keymap[command.id as CommandId]) {
          expect(
            isBindableBinding(binding),
            `${command.id} has unbindable default ${binding} on ${os}`,
          ).toBe(true);
        }
      }
    }
  });

  it("keeps legacy field names in sync with the registry", () => {
    for (const [id, field] of Object.entries(LEGACY_BINDING_FIELDS)) {
      expect(COMMANDS_BY_ID[id as CommandId]).toBeDefined();
      expect(field).toMatch(/^[a-z_]+_key$/);
    }
  });
});

describe("resolveKeymap", () => {
  it("returns factory defaults without settings", () => {
    expect(resolveKeymap(null, "windows")).toEqual(defaultKeymap("windows"));
    expect(resolveKeymap(undefined, "mac")).toEqual(defaultKeymap("mac"));
  });

  it("keeps both redo bindings by default", () => {
    const keymap = resolveKeymap(settings(), "windows");
    expect(keymap.workspace_redo_delete).toEqual(["ctrl+y", ["ctrl", "shift", "z"].join("+")]);
  });

  it("falls back to the legacy single-string fields", () => {
    const keymap = resolveKeymap(settings({ run_request_key: "f5", format_key: "" }), "windows");
    expect(keymap.run_request).toEqual(["f5"]);
    expect(keymap.format).toEqual([]);
  });

  it("prefers stored keymap entries over legacy fields, including []", () => {
    const keymap = resolveKeymap(
      settings({
        keybindings: {
          run_request: ["ctrl+k"],
          format: [],
        },
        run_request_key: "f5",
        format_key: FORMAT_DEFAULT,
      }),
      "windows",
    );
    expect(keymap.run_request).toEqual(["ctrl+k"]);
    expect(keymap.format).toEqual([]);
  });

  it("normalizes aliases and ignores unknown command ids", () => {
    const keymap = resolveKeymap(
      settings({
        keybindings: {
          run_request: ["Control+Shift+F", "control+shift+f"],
          unknown_command: ["ctrl+x"],
        },
      }),
      "windows",
    );
    expect(keymap.run_request).toEqual([["ctrl", "shift", "f"].join("+")]);
    expect(keymap).not.toHaveProperty("unknown_command");
  });

  it("uses the OS-specific defaults", () => {
    const mac = resolveKeymap(settings(), "mac");
    expect(mac.editor_find).toEqual(["meta+f"]);
    expect(mac.save).toEqual(["meta+s"]);
    expect(resolveKeymap(settings(), "windows").open_settings).toEqual(["ctrl+alt+s"]);
    expect(mac.open_settings).toEqual(["meta+,"]);
    expect(mac.workspace_undo_delete).toEqual(["meta+z"]);
    expect(mac.workspace_redo_delete).toEqual(["meta+y", ["meta", "shift", "z"].join("+")]);
    const linux = resolveKeymap(settings(), "linux");
    expect(linux.editor_toggle_block_comment).toEqual(["ctrl+shift+a"]);
  });
});

describe("normalizeBindings", () => {
  it("drops invalid/empty/unbindable entries and dedupes", () => {
    expect(
      normalizeBindings(["Ctrl+F", "ctrl+f", "", "ctrl+shift", 3, "F3", "a", "escape"]),
    ).toEqual(["ctrl+f", "f3"]);
  });
});

describe("conflicts", () => {
  it("detects cross-command claims, alias forms, and one-of-many bindings", () => {
    const keymap = defaultKeymap("windows");
    keymap.run_request = ["ctrl+f"];
    const conflicts = keymapConflicts(keymap);
    expect(conflicts).toHaveLength(1);
    expect(conflicts[0].commandIds).toEqual(["run_request", "editor_find"]);
    expect(conflictingCommandIds(conflicts)).toEqual(new Set(["run_request", "editor_find"]));
  });

  it("ignores empty bindings and duplicates within one command", () => {
    const keymap = defaultKeymap("windows");
    keymap.run_request = [];
    keymap.run_all = ["ctrl+enter", "ctrl+enter"];
    expect(keymapConflicts(keymap)).toEqual([]);
  });
});

describe("matchCommand", () => {
  const keymap = resolveKeymap(settings(), "windows");

  it("matches global commands and preserves multi-binding redo", () => {
    expect(
      matchCommand(keyEvent({ key: "5", code: "Digit5", altKey: true }), "global", keymap),
    ).toBe("tool_console");
    expect(
      matchCommand(keyEvent({ key: "6", code: "Digit6", altKey: true }), "global", keymap),
    ).toBe("tool_streams");
    expect(matchCommand(keyEvent({ key: "y", ctrlKey: true }), "global", keymap)).toBe(
      "workspace_redo_delete",
    );
    expect(
      matchCommand(keyEvent({ key: "z", ctrlKey: true, shiftKey: true }), "global", keymap),
    ).toBe("workspace_redo_delete");
  });

  it("binds Ctrl+Alt+S to opening settings without stealing Ctrl+S", () => {
    expect(
      matchCommand(
        keyEvent({ key: "s", code: "KeyS", ctrlKey: true, altKey: true }),
        "global",
        keymap,
      ),
    ).toBe("open_settings");
    expect(matchCommand(keyEvent({ key: "s", ctrlKey: true }), "global", keymap)).toBe("save");
    expect(
      matchCommand(
        keyEvent({ key: "s", ctrlKey: true, altKey: true, shiftKey: true }),
        "global",
        keymap,
      ),
    ).toBeNull();
  });

  it("matches editor commands with exact modifiers only", () => {
    expect(matchCommand(keyEvent({ key: "Enter", ctrlKey: true }), "editor", keymap)).toBe(
      "run_request",
    );
    expect(
      matchCommand(keyEvent({ key: "Enter", ctrlKey: true, shiftKey: true }), "editor", keymap),
    ).toBeNull();
  });

  it("binds Alt+Enter to the request intention menu", () => {
    expect(matchCommand(keyEvent({ key: "Enter", altKey: true }), "editor", keymap)).toBe(
      "request_intention",
    );
    // Plain Enter must keep typing newlines, and the sibling Enter
    // chords must stay with their own commands.
    expect(matchCommand(keyEvent({ key: "Enter" }), "editor", keymap)).toBeNull();
    expect(
      matchCommand(keyEvent({ key: "Enter", altKey: true, ctrlKey: true }), "editor", keymap),
    ).toBe("run_all");
  });

  it("reports a request_intention binding that collides with run_request", () => {
    const rebound = { ...keymap, request_intention: ["ctrl+enter"] };
    const conflicts = keymapConflicts(rebound);
    expect(conflicts).toHaveLength(1);
    expect(conflicts[0].commandIds).toEqual(["run_request", "request_intention"]);
  });

  it("does not match a command from another scope", () => {
    expect(matchCommand(keyEvent({ key: "s", ctrlKey: true }), "editor", keymap)).toBeNull();
    expect(matchCommand(keyEvent({ key: "f", ctrlKey: true }), "global", keymap)).toBeNull();
  });

  it("ignores IME composition", () => {
    expect(
      matchCommand(keyEvent({ key: "Enter", ctrlKey: true, isComposing: true }), "editor", keymap),
    ).toBeNull();
  });
});

describe("search", () => {
  it("matches label, description, id, raw binding, and pretty binding", () => {
    const label = "Find";
    const description = "Search inside the current file";
    const id = "editor_find";
    const bindings = ["ctrl+f"];
    expect(matchesCommandSearch("find", label, description, id, bindings)).toBe(true);
    expect(matchesCommandSearch("search inside", label, description, id, bindings)).toBe(true);
    expect(matchesCommandSearch("editor_find", label, description, id, bindings)).toBe(true);
    expect(matchesCommandSearch("ctrl+f", label, description, id, bindings)).toBe(true);
    expect(matchesCommandSearch("Ctrl + F", label, description, id, bindings)).toBe(true);
    expect(matchesCommandSearch("replace", label, description, id, bindings)).toBe(false);
  });
});

describe("storage helpers", () => {
  it("writes the full normalized keymap in registry order", () => {
    const keymap = resolveKeymap(settings(), "windows");
    const stored = keymapForStorage(keymap);
    expect(Object.keys(stored)).toEqual(COMMAND_LIST.map((command) => command.id));
    expect(stored.run_request).toEqual(["ctrl+enter"]);
  });

  it("mirrors the first binding into the legacy fields", () => {
    const keymap = resolveKeymap(settings(), "windows");
    keymap.run_all = ["ctrl+alt+enter", "f5"];
    keymap.format = [];
    const legacy = legacyBindingsFromKeymap(keymap);
    expect(legacy.run_all_key).toBe("ctrl+alt+enter");
    expect(legacy.format_key).toBe("");
    expect(legacy.run_request_key).toBe("ctrl+enter");
  });
});
