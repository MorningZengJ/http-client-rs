/**
 * User-configurable editor shortcuts (settings page 快捷键 category).
 *
 * Bindings are stored as `"ctrl+enter"`-style strings and matched
 * against raw keydown events *at dispatch time*, so changing a binding
 * in settings takes effect immediately — no command re-registration.
 */

/** Pretty label for a stored binding ("Ctrl + Enter"), "" when empty. */
export function formatBinding(binding: string): string {
  const parts = binding
    .toLowerCase()
    .split("+")
    .map((part) => part.trim())
    .filter(Boolean);
  if (parts.length === 0) return "";
  const key = parts[parts.length - 1];
  const modifiers = parts.slice(0, -1);
  const labels: Record<string, string> = {
    ctrl: "Ctrl",
    control: "Ctrl",
    alt: "Alt",
    shift: "Shift",
    meta: "Meta",
    cmd: "Cmd",
    command: "Cmd",
  };
  const prettyKey = key === "space" ? "Space" : key.length === 1 ? key.toUpperCase() : key;
  return [...modifiers.map((m) => labels[m] ?? m), prettyKey].join(" + ");
}

/** Build a binding string from a keydown event; null for
 *  modifier-only presses. */
export function bindingFromEvent(event: KeyboardEvent): string | null {
  const key = event.key.toLowerCase();
  if (["control", "alt", "shift", "meta"].includes(key)) return null;
  const parts: string[] = [];
  if (event.ctrlKey) parts.push("ctrl");
  if (event.altKey) parts.push("alt");
  if (event.shiftKey) parts.push("shift");
  if (event.metaKey) parts.push("meta");
  parts.push(key === " " ? "space" : key);
  return parts.join("+");
}

/** Does `event` match the stored `binding`? Exact modifier match —
 *  `ctrl+enter` must not fire on `ctrl+shift+enter`. */
export function matchesBinding(event: KeyboardEvent, binding: string): boolean {
  const parts = binding
    .toLowerCase()
    .split("+")
    .map((part) => part.trim())
    .filter(Boolean);
  if (parts.length === 0) return false;
  const key = parts[parts.length - 1];
  const wantCtrl = parts.includes("ctrl") || parts.includes("control");
  const wantAlt = parts.includes("alt");
  const wantShift = parts.includes("shift");
  const wantMeta = parts.includes("meta") || parts.includes("cmd") || parts.includes("command");
  if (
    event.ctrlKey !== wantCtrl ||
    event.altKey !== wantAlt ||
    event.shiftKey !== wantShift ||
    event.metaKey !== wantMeta
  ) {
    return false;
  }
  const pressed = event.key === " " ? "space" : event.key.toLowerCase();
  return pressed === key;
}
