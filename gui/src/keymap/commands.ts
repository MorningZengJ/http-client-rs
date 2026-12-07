/**
 * Single source of truth for every configurable keyboard command.
 *
 * Pure data — no React, store or Monaco imports — so the settings page,
 * the global dispatcher and the editor dispatcher all read the same
 * defaults, and the tests can validate the registry in isolation.
 *
 * Command ids are TOML-safe snake_case because they are persisted as
 * keys in `settings.toml` (`[keybindings]`).
 */
import { detectOs, type OsKind } from "./os";

export type CommandScope = "global" | "editor";

export type CommandGroup = "application" | "workspace" | "tools" | "editor" | "editing";

export interface CommandDef {
  id: string;
  scope: CommandScope;
  group: CommandGroup;
  /** Translation key for the command name. */
  labelKey: string;
  /** Translation key for the one-line description. */
  descKey: string;
  /** User-facing factory defaults (before OS overrides). */
  defaultBindings: string[];
  /** Per-OS overrides for the user-facing defaults. */
  osDefaults?: { mac?: string[]; linux?: string[] };
  /** Monaco action id for editor-internal commands. */
  monacoAction?: string;
  /**
   * Monaco's own default chords for `monacoAction`, used to shadow the
   * built-in binding in the main editor. Defaults to the user-facing
   * defaults — they must match Monaco's per-OS defaults for the
   * shadowing to be a faithful replacement.
   */
  monacoDefaults?: string[];
  /** Per-OS overrides for `monacoDefaults` (e.g. mac secondary chords). */
  monacoDefaultsByOs?: { mac?: string[]; linux?: string[] };
}

export const COMMANDS = [
  {
    id: "save",
    scope: "global",
    group: "application",
    labelKey: "settings.shortcuts.commands.save.label",
    descKey: "settings.shortcuts.commands.save.desc",
    defaultBindings: ["ctrl+s"],
    // The old Monaco command used CtrlCmd, i.e. Cmd+S on macOS; keep
    // that muscle memory on the platform where Ctrl+S is not the norm.
    osDefaults: { mac: ["meta+s"] },
  },
  {
    id: "open_settings",
    scope: "global",
    group: "application",
    labelKey: "settings.shortcuts.commands.open_settings.label",
    descKey: "settings.shortcuts.commands.open_settings.desc",
    defaultBindings: ["ctrl+alt+s"],
    // macOS Option+S yields "ß" in event.key and letter chords keep
    // character semantics, so use the platform-standard Preferences chord.
    osDefaults: { mac: ["meta+,"] },
  },
  {
    id: "workspace_undo_delete",
    scope: "global",
    group: "workspace",
    labelKey: "settings.shortcuts.commands.workspace_undo_delete.label",
    descKey: "settings.shortcuts.commands.workspace_undo_delete.desc",
    defaultBindings: ["ctrl+z"],
    // The pre-keymap handler accepted Ctrl or Cmd.
    osDefaults: { mac: ["meta+z"] },
  },
  {
    id: "workspace_redo_delete",
    scope: "global",
    group: "workspace",
    labelKey: "settings.shortcuts.commands.workspace_redo_delete.label",
    descKey: "settings.shortcuts.commands.workspace_redo_delete.desc",
    defaultBindings: ["ctrl+y", "ctrl+shift+z"],
    osDefaults: { mac: ["meta+y", "meta+shift+z"] },
  },
  {
    id: "tool_workspace",
    scope: "global",
    group: "tools",
    labelKey: "settings.shortcuts.commands.tool_workspace.label",
    descKey: "settings.shortcuts.commands.tool_workspace.desc",
    defaultBindings: ["alt+1"],
  },
  {
    id: "tool_requests",
    scope: "global",
    group: "tools",
    labelKey: "settings.shortcuts.commands.tool_requests.label",
    descKey: "settings.shortcuts.commands.tool_requests.desc",
    defaultBindings: ["alt+2"],
  },
  {
    id: "tool_exchange",
    scope: "global",
    group: "tools",
    labelKey: "settings.shortcuts.commands.tool_exchange.label",
    descKey: "settings.shortcuts.commands.tool_exchange.desc",
    defaultBindings: ["alt+3"],
  },
  {
    id: "tool_notifications",
    scope: "global",
    group: "tools",
    labelKey: "settings.shortcuts.commands.tool_notifications.label",
    descKey: "settings.shortcuts.commands.tool_notifications.desc",
    defaultBindings: ["alt+4"],
  },
  {
    id: "tool_console",
    scope: "global",
    group: "tools",
    labelKey: "settings.shortcuts.commands.tool_console.label",
    descKey: "settings.shortcuts.commands.tool_console.desc",
    defaultBindings: ["alt+5"],
  },
  {
    id: "tool_streams",
    scope: "global",
    group: "tools",
    labelKey: "settings.shortcuts.commands.tool_streams.label",
    descKey: "settings.shortcuts.commands.tool_streams.desc",
    defaultBindings: ["alt+6"],
  },
  {
    id: "run_request",
    scope: "editor",
    group: "editor",
    labelKey: "settings.shortcuts.commands.run_request.label",
    descKey: "settings.shortcuts.commands.run_request.desc",
    defaultBindings: ["ctrl+enter"],
  },
  {
    id: "run_all",
    scope: "editor",
    group: "editor",
    labelKey: "settings.shortcuts.commands.run_all.label",
    descKey: "settings.shortcuts.commands.run_all.desc",
    defaultBindings: ["ctrl+alt+enter"],
  },
  {
    id: "format",
    scope: "editor",
    group: "editor",
    labelKey: "settings.shortcuts.commands.format.label",
    descKey: "settings.shortcuts.commands.format.desc",
    defaultBindings: ["ctrl+alt+l"],
  },
  {
    id: "trigger_suggest",
    scope: "editor",
    group: "editor",
    labelKey: "settings.shortcuts.commands.trigger_suggest.label",
    descKey: "settings.shortcuts.commands.trigger_suggest.desc",
    defaultBindings: ["alt+/"],
  },
  {
    id: "request_intention",
    scope: "editor",
    group: "editor",
    labelKey: "settings.shortcuts.commands.request_intention.label",
    descKey: "settings.shortcuts.commands.request_intention.desc",
    defaultBindings: ["alt+enter"],
  },
  {
    id: "editor_find",
    scope: "editor",
    group: "editing",
    labelKey: "settings.shortcuts.commands.editor_find.label",
    descKey: "settings.shortcuts.commands.editor_find.desc",
    defaultBindings: ["ctrl+f"],
    osDefaults: { mac: ["meta+f"] },
    monacoAction: "actions.find",
  },
  {
    id: "editor_replace",
    scope: "editor",
    group: "editing",
    labelKey: "settings.shortcuts.commands.editor_replace.label",
    descKey: "settings.shortcuts.commands.editor_replace.desc",
    defaultBindings: ["ctrl+h"],
    osDefaults: { mac: ["meta+alt+f"] },
    monacoAction: "editor.action.startFindReplaceAction",
  },
  {
    id: "editor_find_next",
    scope: "editor",
    group: "editing",
    labelKey: "settings.shortcuts.commands.editor_find_next.label",
    descKey: "settings.shortcuts.commands.editor_find_next.desc",
    defaultBindings: ["f3"],
    osDefaults: { mac: ["meta+g"] },
    monacoAction: "editor.action.nextMatchFindAction",
    // Monaco keeps F3 as a secondary binding on macOS.
    monacoDefaultsByOs: { mac: ["meta+g", "f3"] },
  },
  {
    id: "editor_find_previous",
    scope: "editor",
    group: "editing",
    labelKey: "settings.shortcuts.commands.editor_find_previous.label",
    descKey: "settings.shortcuts.commands.editor_find_previous.desc",
    defaultBindings: ["shift+f3"],
    osDefaults: { mac: ["meta+shift+g"] },
    monacoAction: "editor.action.previousMatchFindAction",
    monacoDefaultsByOs: { mac: ["meta+shift+g", "shift+f3"] },
  },
  {
    id: "editor_goto_line",
    scope: "editor",
    group: "editing",
    labelKey: "settings.shortcuts.commands.editor_goto_line.label",
    descKey: "settings.shortcuts.commands.editor_goto_line.desc",
    defaultBindings: ["ctrl+g"],
    monacoAction: "editor.action.gotoLine",
  },
  {
    id: "editor_quick_command",
    scope: "editor",
    group: "editing",
    labelKey: "settings.shortcuts.commands.editor_quick_command.label",
    descKey: "settings.shortcuts.commands.editor_quick_command.desc",
    defaultBindings: ["f1"],
    monacoAction: "editor.action.quickCommand",
  },
  {
    id: "editor_toggle_line_comment",
    scope: "editor",
    group: "editing",
    labelKey: "settings.shortcuts.commands.editor_toggle_line_comment.label",
    descKey: "settings.shortcuts.commands.editor_toggle_line_comment.desc",
    defaultBindings: ["ctrl+/"],
    osDefaults: { mac: ["meta+/"] },
    monacoAction: "editor.action.commentLine",
  },
  {
    id: "editor_toggle_block_comment",
    scope: "editor",
    group: "editing",
    labelKey: "settings.shortcuts.commands.editor_toggle_block_comment.label",
    descKey: "settings.shortcuts.commands.editor_toggle_block_comment.desc",
    defaultBindings: ["shift+alt+a"],
    osDefaults: { linux: ["ctrl+shift+a"] },
    monacoAction: "editor.action.blockComment",
  },
  {
    id: "editor_delete_line",
    scope: "editor",
    group: "editing",
    labelKey: "settings.shortcuts.commands.editor_delete_line.label",
    descKey: "settings.shortcuts.commands.editor_delete_line.desc",
    defaultBindings: ["ctrl+shift+k"],
    osDefaults: { mac: ["meta+shift+k"] },
    monacoAction: "editor.action.deleteLines",
  },
  {
    id: "editor_duplicate_line",
    scope: "editor",
    group: "editing",
    labelKey: "settings.shortcuts.commands.editor_duplicate_line.label",
    descKey: "settings.shortcuts.commands.editor_duplicate_line.desc",
    defaultBindings: ["shift+alt+down"],
    osDefaults: { linux: ["ctrl+alt+shift+down"] },
    monacoAction: "editor.action.copyLinesDownAction",
  },
  {
    id: "editor_move_line_up",
    scope: "editor",
    group: "editing",
    labelKey: "settings.shortcuts.commands.editor_move_line_up.label",
    descKey: "settings.shortcuts.commands.editor_move_line_up.desc",
    defaultBindings: ["alt+up"],
    monacoAction: "editor.action.moveLinesUpAction",
  },
  {
    id: "editor_move_line_down",
    scope: "editor",
    group: "editing",
    labelKey: "settings.shortcuts.commands.editor_move_line_down.label",
    descKey: "settings.shortcuts.commands.editor_move_line_down.desc",
    defaultBindings: ["alt+down"],
    monacoAction: "editor.action.moveLinesDownAction",
  },
] as const satisfies readonly CommandDef[];

export type CommandId = (typeof COMMANDS)[number]["id"];

export type CommandDefById = (typeof COMMANDS)[number];

/**
 * Widened view for iteration: the `as const` elements that omit an
 * optional field do not carry that property, so code reading
 * `monacoAction`/`osDefaults` must iterate this list.
 */
export const COMMAND_LIST: readonly CommandDef[] = COMMANDS;

export const COMMANDS_BY_ID = Object.fromEntries(
  COMMANDS.map((command) => [command.id, command]),
) as Record<CommandId, CommandDefById>;

export function isCommandId(value: string): value is CommandId {
  return Object.prototype.hasOwnProperty.call(COMMANDS_BY_ID, value);
}

/** Monaco action id for a command, if it is implemented by Monaco. */
export function monacoActionFor(id: CommandId): string | undefined {
  return COMMAND_LIST.find((command) => command.id === id)?.monacoAction;
}

/**
 * Tool-window id → toggle command. Kept as plain strings so this
 * registry stays independent of the layout module (which pulls in
 * React/icon imports).
 */
export const TOOL_COMMAND_IDS: Record<string, CommandId> = {
  workspace: "tool_workspace",
  requests: "tool_requests",
  response: "tool_exchange",
  notifications: "tool_notifications",
  console: "tool_console",
  streams: "tool_streams",
};

export function commandForTool(toolId: string): CommandId | undefined {
  return TOOL_COMMAND_IDS[toolId];
}

/** Sidebar grouping, in display order. */
export const COMMAND_GROUPS = [
  { id: "application", labelKey: "settings.shortcuts.groups.application" },
  { id: "workspace", labelKey: "settings.shortcuts.groups.workspace" },
  { id: "tools", labelKey: "settings.shortcuts.groups.tools" },
  { id: "editor", labelKey: "settings.shortcuts.groups.editor" },
  { id: "editing", labelKey: "settings.shortcuts.groups.editing" },
] as const satisfies readonly { id: CommandGroup; labelKey: string }[];

/** Factory bindings for one command on a given OS. */
export function defaultBindingsFor(command: CommandDef, os: OsKind = detectOs()): string[] {
  if (os === "mac" && command.osDefaults?.mac) return command.osDefaults.mac;
  if (os === "linux" && command.osDefaults?.linux) {
    return command.osDefaults.linux;
  }
  return command.defaultBindings;
}

/** Complete factory keymap for a given OS. */
export function defaultKeymap(os: OsKind = detectOs()): Record<CommandId, string[]> {
  return Object.fromEntries(
    COMMANDS.map((command) => [command.id, [...defaultBindingsFor(command, os)]]),
  ) as Record<CommandId, string[]>;
}

/** Chords Monaco binds for a managed action, used to shadow them. */
export function monacoDefaultsFor(command: CommandDef, os: OsKind = detectOs()): string[] {
  if (os === "mac" && command.monacoDefaultsByOs?.mac) {
    return command.monacoDefaultsByOs.mac;
  }
  if (os === "linux" && command.monacoDefaultsByOs?.linux) {
    return command.monacoDefaultsByOs.linux;
  }
  return command.monacoDefaults ?? defaultBindingsFor(command, os);
}

/**
 * The four shortcut fields that existed before the keymap (kept for
 * deserialization compatibility; the keymap takes precedence).
 */
export type LegacyBindingField =
  "run_request_key" | "run_all_key" | "trigger_suggest_key" | "format_key";

export const LEGACY_BINDING_FIELDS: Partial<Record<CommandId, LegacyBindingField>> = {
  run_request: "run_request_key",
  run_all: "run_all_key",
  trigger_suggest: "trigger_suggest_key",
  format: "format_key",
};
