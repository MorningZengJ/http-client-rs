/**
 * Keymap resolution and validation.
 *
 * Persisted settings store command id → binding list overrides. The
 * registry supplies defaults, so a missing command always has a usable
 * binding and adding a command never needs a storage migration.
 */
import type { AppSettings } from "../types";
import { formatBinding, isBindableBinding, matchesBinding, normalizeBinding } from "../editor/shortcuts";
import {
  COMMANDS,
  LEGACY_BINDING_FIELDS,
  defaultKeymap,
  type CommandId,
  type CommandScope,
  type LegacyBindingField,
} from "./commands";
import { detectOs, type OsKind } from "./os";

export type ResolvedKeymap = Record<CommandId, string[]>;

export interface KeymapConflict {
  binding: string;
  commandIds: CommandId[];
}

/**
 * Canonicalize a stored list: drop blanks/invalid entries, dedupe.
 * `isBindableBinding` also protects hand-edited files: a bare letter
 * would otherwise swallow typing in the editor.
 */
export function normalizeBindings(list: unknown): string[] {
  if (!Array.isArray(list)) return [];
  const result: string[] = [];
  for (const raw of list) {
    if (typeof raw !== "string") continue;
    const binding = normalizeBinding(raw);
    if (!binding || !isBindableBinding(binding)) continue;
    if (!result.includes(binding)) result.push(binding);
  }
  return result;
}

/**
 * Resolve every command's effective bindings.
 *
 * Precedence: stored keymap entry → legacy single-string field (the
 * four pre-keymap settings) → registry default. An explicit empty
 * array survives as "unbound". Settings may be `null` before startup
 * finishes; defaults are returned then.
 */
export function resolveKeymap(
  settings: AppSettings | null | undefined,
  os: OsKind = detectOs(),
): ResolvedKeymap {
  const resolved = defaultKeymap(os);
  if (!settings) return resolved;

  const stored = settings.keybindings;
  for (const command of COMMANDS) {
    if (stored && Object.prototype.hasOwnProperty.call(stored, command.id)) {
      resolved[command.id] = normalizeBindings(stored[command.id]);
      continue;
    }
    const legacyField: LegacyBindingField | undefined =
      LEGACY_BINDING_FIELDS[command.id];
    if (legacyField) {
      const raw = settings[legacyField];
      if (typeof raw === "string") {
        resolved[command.id] = raw ? normalizeBindings([raw]) : [];
      }
    }
  }
  return resolved;
}

/** First command (registry order) whose binding matches `event`. */
export function matchCommand(
  event: KeyboardEvent,
  scope: CommandScope,
  keymap: ResolvedKeymap,
): CommandId | null {
  for (const command of COMMANDS) {
    if (command.scope !== scope) continue;
    const bindings = keymap[command.id] ?? [];
    for (const binding of bindings) {
      if (matchesBinding(event, binding)) return command.id;
    }
  }
  return null;
}

/** Bindings claimed by more than one command. */
export function keymapConflicts(
  keymap: Record<string, readonly string[] | undefined>,
): KeymapConflict[] {
  const owners = new Map<string, CommandId[]>();
  for (const command of COMMANDS) {
    for (const raw of keymap[command.id] ?? []) {
      const binding = normalizeBinding(raw);
      if (!binding) continue;
      const ids = owners.get(binding);
      if (!ids) owners.set(binding, [command.id]);
      else if (!ids.includes(command.id)) ids.push(command.id);
    }
  }
  return [...owners.entries()]
    .filter(([, commandIds]) => commandIds.length > 1)
    .map(([binding, commandIds]) => ({ binding, commandIds }));
}

/** Commands whose binding conflicts with another command. */
export function conflictingCommandIds(conflicts: KeymapConflict[]): Set<CommandId> {
  const ids = new Set<CommandId>();
  for (const conflict of conflicts) {
    for (const id of conflict.commandIds) ids.add(id);
  }
  return ids;
}

/**
 * Full, normalized keymap written to `settings.toml`. Every registry
 * command is present (defaults included), so the file is
 * self-describing and the legacy string fields are shadowed after the
 * first save.
 */
export function keymapForStorage(
  keymap: ResolvedKeymap,
): Record<CommandId, string[]> {
  return Object.fromEntries(
    COMMANDS.map((command) => [
      command.id,
      normalizeBindings(keymap[command.id] ?? []),
    ]),
  ) as Record<CommandId, string[]>;
}

/** Legacy single-string fields kept in sync for older builds. */
export function legacyBindingsFromKeymap(
  keymap: ResolvedKeymap,
): Record<LegacyBindingField, string> {
  const first = (id: CommandId) => keymap[id]?.[0] ?? "";
  return {
    run_request_key: first("run_request"),
    run_all_key: first("run_all"),
    trigger_suggest_key: first("trigger_suggest"),
    format_key: first("format"),
  };
}

/**
 * Settings-page search: match the localized label/description, the
 * command id, raw bindings, or pretty-printed bindings. Whitespace is
 * ignored so "ctrl + f", "ctrl+f" and "CTRLF" all work.
 */
export function matchesCommandSearch(
  query: string,
  label: string,
  description: string,
  commandId: string,
  bindings: readonly string[],
): boolean {
  const needle = query.trim().toLowerCase().replace(/\s+/g, "");
  if (!needle) return true;
  const haystacks = [
    label.toLowerCase(),
    description.toLowerCase(),
    commandId.toLowerCase(),
    ...bindings.map((binding) => binding.toLowerCase()),
    ...bindings.map((binding) =>
      formatBinding(binding).toLowerCase().replace(/\s+/g, ""),
    ),
  ];
  return haystacks.some((value) => value.replace(/\s+/g, "").includes(needle));
}
