import type { EditorColorScheme } from "../types";

/**
 * Theme bridge.
 *
 * Settings saves re-apply the editor theme. The store must not import
 * the editor runtime for that (it would put `monaco-editor` in the
 * startup chunk), so it calls this safe applier instead; the real
 * implementation registers itself when the editor runtime loads.
 *
 * The startup call happens before the lazy editor chunk loads, so the
 * requested colors are held and applied on registration — otherwise the
 * persisted editor colors would be silently lost until the next save.
 */
export type ThemeApplier = (colors?: Partial<EditorColorScheme> | null) => void;

let applier: ThemeApplier | null = null;
let pendingColors: Partial<EditorColorScheme> | null = null;
let hasPending = false;

/** Registered by `editor/httpThemeRuntime.ts` on module load. */
export function registerThemeApplier(next: ThemeApplier | null): void {
  applier = next;
  if (applier && hasPending) {
    hasPending = false;
    applier(pendingColors);
  }
}

export function applyThemeSafely(colors?: Partial<EditorColorScheme> | null): void {
  if (applier) {
    applier(colors);
    return;
  }
  // Editor runtime not loaded yet: remember the last request.
  pendingColors = colors ?? null;
  hasPending = true;
}
