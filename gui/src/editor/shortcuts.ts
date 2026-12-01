/**
 * Keyboard-binding grammar shared by the settings recorder, the global
 * dispatcher, and the Monaco keymap.
 *
 * Bindings are stored as canonical `"ctrl+enter"`-style strings and
 * matched against raw keydown events *at dispatch time*, so changing a
 * binding in settings takes effect immediately — no command
 * re-registration.
 *
 * The grammar has no chords ("ctrl+k ctrl+c") on purpose: the recorder
 * cannot capture them and the app does not use them.
 */

export interface ParsedBinding {
  ctrl: boolean;
  alt: boolean;
  shift: boolean;
  meta: boolean;
  /** Normalized key token: `enter`, `f3`, `arrowup`, `a`, `/`, ... */
  key: string;
}

type Modifier = "ctrl" | "alt" | "shift" | "meta";

const MODIFIER_ORDER: readonly Modifier[] = ["ctrl", "alt", "shift", "meta"];

const MODIFIER_ALIASES: Record<string, Modifier> = {
  ctrl: "ctrl",
  control: "ctrl",
  alt: "alt",
  option: "alt",
  shift: "shift",
  meta: "meta",
  cmd: "meta",
  command: "meta",
  win: "meta",
  super: "meta",
};

const KEY_ALIASES: Record<string, string> = {
  " ": "space",
  spacebar: "space",
  esc: "escape",
  return: "enter",
  up: "arrowup",
  down: "arrowdown",
  left: "arrowleft",
  right: "arrowright",
  del: "delete",
  ins: "insert",
  pgup: "pageup",
  pgdn: "pagedown",
};

/** `event.key` values that differ from the stored token. */
function eventKey(key: string): string {
  const lower = key.toLowerCase();
  return KEY_ALIASES[lower] ?? lower;
}

/**
 * Physical-layout fallback for keys whose `event.key` changes with the
 * layout. Alt+1 yields "¡" on macOS and Alt+/ may yield "÷" on some
 * layouts; the digit/slash position is what the binding means.
 */
function physicalKey(code: string): string | null {
  const digit = /^Digit([0-9])$/.exec(code);
  if (digit) return digit[1];
  const numpad = /^Numpad([0-9])$/.exec(code);
  if (numpad) return numpad[1];
  if (code === "Slash") return "/";
  return null;
}

/** Parse a stored binding; `null` when it names no key or is empty. */
export function parseBinding(binding: string): ParsedBinding | null {
  if (!binding) return null;
  const parts = binding
    .toLowerCase()
    .split("+")
    .map((part) => part.trim())
    .filter(Boolean);
  if (parts.length === 0) return null;

  const modifiers = new Set<Modifier>();
  let key: string | null = null;
  for (const part of parts) {
    const modifier = MODIFIER_ALIASES[part];
    if (modifier) {
      modifiers.add(modifier);
      continue;
    }
    key = KEY_ALIASES[part] ?? part;
  }
  if (!key) return null;
  return {
    ctrl: modifiers.has("ctrl"),
    alt: modifiers.has("alt"),
    shift: modifiers.has("shift"),
    meta: modifiers.has("meta"),
    key,
  };
}

/** Canonical stored form: modifier order fixed, key lower-cased. */
export function normalizeBinding(binding: string): string {
  const parsed = parseBinding(binding);
  if (!parsed) return "";
  return [...MODIFIER_ORDER.filter((modifier) => parsed[modifier]), parsed.key].join(
    "+",
  );
}

const KEY_LABELS: Record<string, string> = {
  space: "Space",
  escape: "Esc",
  enter: "Enter",
  tab: "Tab",
  backspace: "Backspace",
  delete: "Delete",
  insert: "Insert",
  home: "Home",
  end: "End",
  pageup: "PageUp",
  pagedown: "PageDown",
  arrowup: "Up",
  arrowdown: "Down",
  arrowleft: "Left",
  arrowright: "Right",
};

function formatKey(key: string): string {
  const label = KEY_LABELS[key];
  if (label) return label;
  if (key.length === 1) return key.toUpperCase();
  const fkey = /^f([1-9]|1[0-9]|2[0-4])$/.exec(key);
  if (fkey) return `F${fkey[1]}`;
  return key.charAt(0).toUpperCase() + key.slice(1);
}

/** Pretty label for a stored binding ("Ctrl + Shift + F3"), "" when empty. */
export function formatBinding(binding: string): string {
  const parsed = parseBinding(binding);
  if (!parsed) return "";
  const labels: string[] = [];
  if (parsed.ctrl) labels.push("Ctrl");
  if (parsed.alt) labels.push("Alt");
  if (parsed.shift) labels.push("Shift");
  if (parsed.meta) labels.push("Meta");
  labels.push(formatKey(parsed.key));
  return labels.join(" + ");
}

/** Build a canonical binding from a keydown event; null for
 *  modifier-only presses. */
export function bindingFromEvent(event: KeyboardEvent): string | null {
  const key = eventKey(event.key);
  if (["control", "alt", "shift", "meta"].includes(key)) return null;
  const parts: string[] = [];
  if (event.ctrlKey) parts.push("ctrl");
  if (event.altKey) parts.push("alt");
  if (event.shiftKey) parts.push("shift");
  if (event.metaKey) parts.push("meta");
  // Alt+digit/slash produce layout characters ("¡", "÷") on macOS and
  // some layouts; record the physical key the user means.
  const physical = event.altKey ? physicalKey(event.code) : null;
  parts.push(physical ?? key);
  return parts.join("+");
}

/** Does `event` match the stored `binding`? Exact modifier match —
 *  `ctrl+enter` must not fire on `ctrl+shift+enter`. */
export function matchesBinding(event: KeyboardEvent, binding: string): boolean {
  // Never interpret keys that belong to an IME composition (e.g.
  // Ctrl+Enter committing a candidate).
  if (event.isComposing) return false;
  const parsed = parseBinding(binding);
  if (!parsed) return false;
  if (
    event.ctrlKey !== parsed.ctrl ||
    event.altKey !== parsed.alt ||
    event.shiftKey !== parsed.shift ||
    event.metaKey !== parsed.meta
  ) {
    return false;
  }
  const pressed = eventKey(event.key);
  if (pressed === parsed.key) return true;
  // Only digit/slash bindings fall back to the physical key: for
  // letters we keep character semantics (AZERTY "a" is KeyQ).
  if (/^[0-9]$/.test(parsed.key) || parsed.key === "/") {
    return physicalKey(event.code) === parsed.key;
  }
  return false;
}

/**
 * Reject bindings that would make the app unusable:
 * - Tab/Escape must keep their focus/dialog semantics.
 * - Bare printable keys would swallow typing in the editor and inputs.
 *   Function keys (F1–F24, with optional Shift) are the only safe
 *   modifier-free bindings.
 */
export function isBindableBinding(binding: string): boolean {
  const parsed = parseBinding(binding);
  if (!parsed) return false;
  if (parsed.key === "tab" || parsed.key === "escape") return false;
  if (/^f([1-9]|1[0-9]|2[0-4])$/.test(parsed.key)) return true;
  return parsed.ctrl || parsed.alt || parsed.meta;
}
