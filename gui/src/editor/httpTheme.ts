import type * as Monaco from "monaco-editor";
import type { EditorColorScheme } from "../types";

/** Monaco theme id used by every editor surface in the app. */
export const HTTP_THEME_ID = "httpc-dark";

/**
 * Built-in `.http` editor palette. This is the single source of truth for
 * the default theme; `httpLanguage.ts` no longer hardcodes colors.
 *
 * Defaults intentionally keep today's look: header values white
 * (`#E7E9EE`), `{{variables}}` amber (`#F2A93B`).
 */
export const DEFAULT_EDITOR_COLORS: EditorColorScheme = {
  // Syntax tokens
  separator: "#F2A93B",
  comment: "#5F6675",
  keyword: "#6BA3F7",
  variable: "#F2A93B",
  annotation: "#A78BFA",
  attribute_name: "#8B93A3",
  attribute_value: "#E7E9EE",
  string: "#5BD69A",
  number: "#FF9F43",
  keyword_constant: "#FF9F43",
  // Custom header names in `.headers.*` files. Deliberately cyan so it
  // is distinct from known headers (keyword blue), values (green) and
  // ordinary mapping keys (attribute_name gray).
  header_custom: "#4FC3D9",
  // Editor chrome
  editor_background: "#0E1116",
  editor_foreground: "#E7E9EE",
  editor_line_highlight_background: "#161B24",
  editor_line_number_foreground: "#3A4254",
  editor_line_number_active_foreground: "#8B93A3",
  editor_cursor_foreground: "#F2A93B",
  editor_selection_background: "#2A3548",
  editor_inactive_selection_background: "#1E2633",
  editor_indent_guide_background: "#1E242F",
  editor_indent_guide_active_background: "#2A3140",
  editor_widget_background: "#1A1F29",
  editor_widget_border: "#262C38",
  editor_suggest_widget_background: "#1A1F29",
  editor_suggest_widget_border: "#262C38",
  editor_suggest_widget_selected_background: "#2A3140",
  input_background: "#13171E",
  input_border: "#262C38",
  focus_border: "#F2A93B",
  scrollbar_slider_background: "#2A314066",
  scrollbar_slider_hover_background: "#3A4254AA",
  scrollbar_slider_active_background: "#3A4254DD",
};

const HEX_COLOR_RE = /^#(?:[0-9a-fA-F]{6}|[0-9a-fA-F]{8})$/;

/** `#RRGGBB` or `#RRGGBBAA` (leading `#` required). */
export function isValidHexColor(value: string): boolean {
  return HEX_COLOR_RE.test(value.trim());
}

const COLOR_KEYS = Object.keys(DEFAULT_EDITOR_COLORS) as (keyof EditorColorScheme)[];

/**
 * Merge user colors with defaults: invalid/empty/missing entries fall back
 * to the built-in palette. Always returns a fully-populated scheme so the
 * theme builder never sees a partial or corrupt settings table.
 */
export function resolveEditorColors(input?: Partial<EditorColorScheme> | null): EditorColorScheme {
  const resolved: EditorColorScheme = { ...DEFAULT_EDITOR_COLORS };
  if (!input) return resolved;
  for (const key of COLOR_KEYS) {
    const value = input[key];
    if (typeof value === "string" && isValidHexColor(value)) {
      resolved[key] = value.trim();
    }
  }
  return resolved;
}

interface TokenRuleSpec {
  field: keyof EditorColorScheme;
  token: string;
  fontStyle?: string;
}

/**
 * Syntax token → (scheme field, Monaco token name). Font styles are not
 * user-configurable and stay as shipped.
 */
const TOKEN_RULES: readonly TokenRuleSpec[] = [
  { field: "separator", token: "separator", fontStyle: "bold" },
  { field: "comment", token: "comment", fontStyle: "italic" },
  { field: "keyword", token: "keyword", fontStyle: "bold" },
  { field: "variable", token: "variable" },
  { field: "annotation", token: "annotation" },
  { field: "attribute_name", token: "attribute.name" },
  { field: "attribute_value", token: "attribute.value" },
  { field: "string", token: "string" },
  { field: "number", token: "number" },
  { field: "keyword_constant", token: "keyword.constant" },
  // Other Monaco language features (YAML / JSON / TOML / INI). With
  // `inherit: false` these would otherwise keep the default foreground;
  // mapping them onto the existing scheme fields keeps user colors
  // meaningful for header-rule files too.
  { field: "attribute_name", token: "type" }, // YAML mapping keys
  { field: "attribute_name", token: "operators" }, // YAML `:` separator
  { field: "annotation", token: "tag" }, // YAML tags
  { field: "attribute_name", token: "key" }, // TOML / INI keys
  { field: "keyword", token: "metatag" }, // TOML / INI tables
  { field: "attribute_name", token: "delimiter" },
  { field: "attribute_name", token: "punctuation" },
  { field: "attribute_name", token: "string.key.json" },
  { field: "keyword_constant", token: "keyword.json" },
  // Semantic tokens from headersLanguages.ts: known vs custom header
  // names inside `.headers.*` files.
  { field: "keyword", token: "knownHeader", fontStyle: "bold" },
  { field: "header_custom", token: "customHeader" },
];

/** Scheme field → Monaco theme color key. */
const CHROME_KEYS: readonly [keyof EditorColorScheme, string][] = [
  ["editor_background", "editor.background"],
  ["editor_foreground", "editor.foreground"],
  ["editor_line_highlight_background", "editor.lineHighlightBackground"],
  ["editor_line_number_foreground", "editorLineNumber.foreground"],
  ["editor_line_number_active_foreground", "editorLineNumber.activeForeground"],
  ["editor_cursor_foreground", "editorCursor.foreground"],
  ["editor_selection_background", "editor.selectionBackground"],
  ["editor_inactive_selection_background", "editor.inactiveSelectionBackground"],
  ["editor_indent_guide_background", "editorIndentGuide.background1"],
  ["editor_indent_guide_active_background", "editorIndentGuide.activeBackground1"],
  ["editor_widget_background", "editorWidget.background"],
  ["editor_widget_border", "editorWidget.border"],
  ["editor_suggest_widget_background", "editorSuggestWidget.background"],
  ["editor_suggest_widget_border", "editorSuggestWidget.border"],
  ["editor_suggest_widget_selected_background", "editorSuggestWidget.selectedBackground"],
  ["input_background", "input.background"],
  ["input_border", "input.border"],
  ["focus_border", "focusBorder"],
  ["scrollbar_slider_background", "scrollbarSlider.background"],
  ["scrollbar_slider_hover_background", "scrollbarSlider.hoverBackground"],
  ["scrollbar_slider_active_background", "scrollbarSlider.activeBackground"],
];

/** Build the Monaco theme definition from a resolved color scheme. */
export function buildHttpTheme(colors: EditorColorScheme): Monaco.editor.IStandaloneThemeData {
  const rules: Monaco.editor.ITokenThemeRule[] = TOKEN_RULES.map(({ field, token, fontStyle }) => ({
    token,
    // Monaco token rule foregrounds are bare hex, no `#`, no alpha.
    foreground: colors[field].replace(/^#/, "").slice(0, 6),
    ...(fontStyle ? { fontStyle } : {}),
  }));
  const themeColors: Record<string, string> = {};
  for (const [field, key] of CHROME_KEYS) {
    themeColors[key] = colors[field];
  }
  return { base: "vs-dark", inherit: false, rules, colors: themeColors };
}
