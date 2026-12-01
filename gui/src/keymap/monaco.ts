/**
 * Monaco integration for the configurable keymap.
 *
 * The main editor dispatches every managed editor command from
 * `editor.onKeyDown`. Monaco still has its own default chord for those
 * actions, so each main editor installs *shadow* rules: a per-editor
 * no-op command bound to Monaco's native chord. Dynamic rules are
 * resolved after built-ins (weight 1000) and only match while that
 * editor is focused (`editorId`), so other Monaco instances —
 * BodyViewer, import preview, logs — keep their built-in behavior.
 *
 * Rules are static: user bindings are read per key event by the
 * dispatcher, so changing a binding never re-registers anything.
 */
import type * as Monaco from "monaco-editor";
import { parseBinding } from "../editor/shortcuts";
import { COMMAND_LIST, monacoDefaultsFor } from "./commands";
import { detectOs, type OsKind } from "./os";

type MonacoApi = typeof import("monaco-editor");

const SHADOW_PREFIX = "httpc.shadow.";
const registeredShadowCommands = new Set<string>();

const NAMED_KEYS: Record<string, string> = {
  enter: "Enter",
  space: "Space",
  escape: "Escape",
  tab: "Tab",
  backspace: "Backspace",
  delete: "Delete",
  insert: "Insert",
  home: "Home",
  end: "End",
  pageup: "PageUp",
  pagedown: "PageDown",
  arrowup: "UpArrow",
  arrowdown: "DownArrow",
  arrowleft: "LeftArrow",
  arrowright: "RightArrow",
};

const SYMBOL_KEYS: Record<string, string> = {
  "/": "Slash",
  "\\": "Backslash",
  ";": "Semicolon",
  "'": "Quote",
  ",": "Comma",
  ".": "Period",
  "-": "Minus",
  "=": "Equal",
  "[": "BracketLeft",
  "]": "BracketRight",
  "`": "Backquote",
};

function keyCodeFor(monaco: MonacoApi, key: string): number | null {
  const codes = monaco.KeyCode as unknown as Record<string, number>;
  let name: string | null = null;
  if (key.length === 1) {
    if (/[a-z]/.test(key)) name = `Key${key.toUpperCase()}`;
    else if (/[0-9]/.test(key)) name = `Digit${key}`;
    else name = SYMBOL_KEYS[key] ?? null;
  } else if (NAMED_KEYS[key]) {
    name = NAMED_KEYS[key];
  } else {
    const fkey = /^f([1-9]|1[0-9]|2[0-4])$/.exec(key);
    if (fkey) name = `F${fkey[1]}`;
  }
  if (!name) return null;
  const code = codes[name];
  return typeof code === "number" ? code : null;
}

/**
 * Encode a stored binding as a Monaco keybinding number.
 *
 * `ctrl` means the physical Control key and `meta` the OS key (Cmd on
 * macOS, Win elsewhere), matching `matchesBinding`'s literal
 * semantics. Monaco's `CtrlCmd`/`WinCtrl` bits are exactly those two
 * roles, swapped per platform.
 */
export function bindingToMonacoKeybinding(
  monaco: MonacoApi,
  binding: string,
  os: OsKind = detectOs(),
): number | null {
  const parsed = parseBinding(binding);
  if (!parsed) return null;
  const keyCode = keyCodeFor(monaco, parsed.key);
  if (keyCode == null) return null;

  const ctrlBit = os === "mac" ? monaco.KeyMod.WinCtrl : monaco.KeyMod.CtrlCmd;
  const metaBit = os === "mac" ? monaco.KeyMod.CtrlCmd : monaco.KeyMod.WinCtrl;
  let modifiers = 0;
  if (parsed.ctrl) modifiers |= ctrlBit;
  if (parsed.meta) modifiers |= metaBit;
  if (parsed.alt) modifiers |= monaco.KeyMod.Alt;
  if (parsed.shift) modifiers |= monaco.KeyMod.Shift;
  return modifiers | keyCode;
}

function shadowCommandId(actionId: string): string {
  return `${SHADOW_PREFIX}${actionId}`;
}

/**
 * Register the no-op commands backing the shadow rules. Commands live
 * for the app lifetime; registering twice throws, hence the guard and
 * the catch (HMR re-imports reset the module-level set).
 */
function ensureShadowCommands(monaco: MonacoApi): void {
  for (const command of COMMAND_LIST) {
    if (!command.monacoAction) continue;
    const id = shadowCommandId(command.monacoAction);
    if (registeredShadowCommands.has(id)) continue;
    try {
      monaco.editor.addCommand({ id, run: () => undefined });
    } catch {
      /* already registered by a previous module instance */
    }
    registeredShadowCommands.add(id);
  }
}

/**
 * Install this editor instance's shadow rules. Returns a disposable to
 * call from the editor's cleanup; `null` when nothing was bound.
 */
export function installMonacoShadowRules(
  monaco: MonacoApi,
  editor: Monaco.editor.IStandaloneCodeEditor,
  os: OsKind = detectOs(),
): Monaco.IDisposable | null {
  ensureShadowCommands(monaco);
  // `editorTextFocus` keeps the shadow off while an editor widget
  // (find/replace input, suggest list) owns the keyboard, so those
  // widgets keep their native keys; our dispatcher only runs for
  // text-area key events anyway.
  const when = `editorId == '${editor.getId()}' && editorTextFocus`;
  const rules: Monaco.editor.IKeybindingRule[] = [];
  for (const command of COMMAND_LIST) {
    if (!command.monacoAction) continue;
    for (const binding of monacoDefaultsFor(command, os)) {
      const keybinding = bindingToMonacoKeybinding(monaco, binding, os);
      if (keybinding == null) continue;
      rules.push({
        keybinding,
        command: shadowCommandId(command.monacoAction),
        when,
      });
    }
  }
  if (rules.length === 0) return null;
  return monaco.editor.addKeybindingRules(rules);
}
