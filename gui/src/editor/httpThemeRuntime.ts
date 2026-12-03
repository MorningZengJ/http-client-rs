import { monaco } from "./setup";
import { HTTP_THEME_ID, buildHttpTheme, resolveEditorColors } from "./httpTheme";
import { registerThemeApplier } from "./themeBridge";
import type { EditorColorScheme } from "../types";

let themeDefined = false;

/** Define/refresh the theme without touching live editors. */
export function defineHttpTheme(colors?: Partial<EditorColorScheme> | null): void {
  monaco.editor.defineTheme(HTTP_THEME_ID, buildHttpTheme(resolveEditorColors(colors)));
  themeDefined = true;
}

/**
 * Define the built-in theme once. If saved user colors were applied
 * before a late language registration, this must not overwrite them.
 */
export function ensureDefaultHttpTheme(): void {
  if (!themeDefined) defineHttpTheme();
}

/**
 * Redefine the theme and apply it globally. `@monaco-editor/react` only
 * calls `setTheme` when the `theme` prop string changes, so a same-name
 * redefinition needs this explicit call to refresh every editor surface.
 */
export function applyHttpTheme(colors?: Partial<EditorColorScheme> | null): void {
  defineHttpTheme(colors);
  monaco.editor.setTheme(HTTP_THEME_ID);
}

// Settings changes reach the theme through the store's safe applier;
// register the real implementation once the editor runtime exists.
registerThemeApplier(applyHttpTheme);
