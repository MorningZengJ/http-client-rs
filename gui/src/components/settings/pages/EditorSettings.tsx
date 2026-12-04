import { Button } from "@mantine/core";
import { useTranslation } from "react-i18next";
import { DEFAULT_EDITOR_COLORS, isValidHexColor } from "../../../editor/httpTheme";
import type { EditorColorScheme } from "../../../types";
import {
  SettingsColorInput,
  SettingsRow,
  SettingsSection,
  SettingsStatus,
  SettingsSwitch,
  SettingsTextInput,
} from "../primitives";
import type { SectionProps } from "./sectionProps";

/** Syntax-token colors (the Monarch theme rules). */
const SYNTAX_ROWS = [
  { field: "separator", labelKey: "settings.editor.colors.syntax.separator" },
  { field: "comment", labelKey: "settings.editor.colors.syntax.comment" },
  { field: "keyword", labelKey: "settings.editor.colors.syntax.keyword" },
  { field: "variable", labelKey: "settings.editor.colors.syntax.variable" },
  { field: "annotation", labelKey: "settings.editor.colors.syntax.annotation" },
  {
    field: "attribute_name",
    labelKey: "settings.editor.colors.syntax.attribute_name",
  },
  {
    field: "header_custom",
    labelKey: "settings.editor.colors.syntax.header_custom",
  },
  {
    field: "attribute_value",
    labelKey: "settings.editor.colors.syntax.attribute_value",
  },
  { field: "string", labelKey: "settings.editor.colors.syntax.string" },
  { field: "number", labelKey: "settings.editor.colors.syntax.number" },
  {
    field: "keyword_constant",
    labelKey: "settings.editor.colors.syntax.keyword_constant",
  },
] as const;

/** Editor chrome colors (Monaco theme `colors`). */
const CHROME_ROWS = [
  {
    field: "editor_background",
    labelKey: "settings.editor.colors.chrome.editor_background",
  },
  {
    field: "editor_foreground",
    labelKey: "settings.editor.colors.chrome.editor_foreground",
  },
  {
    field: "editor_line_highlight_background",
    labelKey: "settings.editor.colors.chrome.editor_line_highlight_background",
  },
  {
    field: "editor_line_number_foreground",
    labelKey: "settings.editor.colors.chrome.editor_line_number_foreground",
  },
  {
    field: "editor_line_number_active_foreground",
    labelKey: "settings.editor.colors.chrome.editor_line_number_active_foreground",
  },
  {
    field: "editor_cursor_foreground",
    labelKey: "settings.editor.colors.chrome.editor_cursor_foreground",
  },
  {
    field: "editor_selection_background",
    labelKey: "settings.editor.colors.chrome.editor_selection_background",
  },
  {
    field: "editor_inactive_selection_background",
    labelKey: "settings.editor.colors.chrome.editor_inactive_selection_background",
  },
  {
    field: "editor_indent_guide_background",
    labelKey: "settings.editor.colors.chrome.editor_indent_guide_background",
  },
  {
    field: "editor_indent_guide_active_background",
    labelKey: "settings.editor.colors.chrome.editor_indent_guide_active_background",
  },
  {
    field: "editor_widget_background",
    labelKey: "settings.editor.colors.chrome.editor_widget_background",
  },
  {
    field: "editor_widget_border",
    labelKey: "settings.editor.colors.chrome.editor_widget_border",
  },
  {
    field: "editor_suggest_widget_background",
    labelKey: "settings.editor.colors.chrome.editor_suggest_widget_background",
  },
  {
    field: "editor_suggest_widget_border",
    labelKey: "settings.editor.colors.chrome.editor_suggest_widget_border",
  },
  {
    field: "editor_suggest_widget_selected_background",
    labelKey: "settings.editor.colors.chrome.editor_suggest_widget_selected_background",
  },
  {
    field: "input_background",
    labelKey: "settings.editor.colors.chrome.input_background",
  },
  {
    field: "input_border",
    labelKey: "settings.editor.colors.chrome.input_border",
  },
  {
    field: "focus_border",
    labelKey: "settings.editor.colors.chrome.focus_border",
  },
  {
    field: "scrollbar_slider_background",
    labelKey: "settings.editor.colors.chrome.scrollbar_slider_background",
  },
  {
    field: "scrollbar_slider_hover_background",
    labelKey: "settings.editor.colors.chrome.scrollbar_slider_hover_background",
  },
  {
    field: "scrollbar_slider_active_background",
    labelKey: "settings.editor.colors.chrome.scrollbar_slider_active_background",
  },
] as const;

/** Colors with an alpha channel (edited as text to preserve `#RRGGBBAA`). */
const ALPHA_FIELDS: ReadonlySet<keyof EditorColorScheme> = new Set([
  "scrollbar_slider_background",
  "scrollbar_slider_hover_background",
  "scrollbar_slider_active_background",
]);

export function EditorSettings({ draft, patch }: SectionProps) {
  const { t } = useTranslation();

  const setColor = (field: keyof EditorColorScheme, value: string) => {
    const next: EditorColorScheme = { ...draft.editor_colors };
    next[field] = value;
    patch({ editor_colors: next });
  };

  const resetFields = (fields: readonly (keyof EditorColorScheme)[]) => {
    const next: EditorColorScheme = { ...draft.editor_colors };
    for (const field of fields) next[field] = DEFAULT_EDITOR_COLORS[field];
    patch({ editor_colors: next });
  };

  return (
    <>
      <SettingsSection title={t("settings.editor.behavior.title")}>
        <SettingsSwitch
          label={t("settings.editor.behavior.ignoreCase")}
          description={t("settings.editor.behavior.ignoreCaseDescription")}
          checked={draft.completion_ignore_case}
          onChange={(checked) => patch({ completion_ignore_case: checked })}
        />
        <SettingsSwitch
          label={t("settings.editor.behavior.wordWrap")}
          checked={draft.word_wrap}
          onChange={(checked) => patch({ word_wrap: checked })}
        />
      </SettingsSection>

      <SettingsSection
        title={t("settings.editor.colors.syntaxTitle")}
        hint={t("settings.editor.colors.hint")}
      >
        {SYNTAX_ROWS.map(({ field, labelKey }) => (
          <SettingsRow key={field} label={t(labelKey)}>
            <SettingsColorInput
              label={t(labelKey)}
              value={draft.editor_colors[field]}
              onChange={(value) => setColor(field, value)}
            />
          </SettingsRow>
        ))}
        <SettingsRow label={t("settings.editor.colors.reset")}>
          <Button
            size="xs"
            variant="default"
            onClick={() => resetFields(SYNTAX_ROWS.map((row) => row.field))}
          >
            {t("settings.editor.colors.resetAction")}
          </Button>
        </SettingsRow>
      </SettingsSection>

      <SettingsSection title={t("settings.editor.colors.chromeTitle")}>
        {CHROME_ROWS.map(({ field, labelKey }) => {
          const label = t(labelKey);
          const value = draft.editor_colors[field];
          return (
            <SettingsRow key={field} label={label}>
              {ALPHA_FIELDS.has(field) ? (
                <>
                  <SettingsTextInput
                    label={label}
                    value={value}
                    width={170}
                    onChange={(next) => setColor(field, next)}
                  />
                  {isValidHexColor(value) ? null : (
                    <SettingsStatus tone="warning">
                      {t("settings.editor.colors.invalid")}
                    </SettingsStatus>
                  )}
                </>
              ) : (
                <SettingsColorInput
                  label={label}
                  value={value}
                  onChange={(next) => setColor(field, next)}
                />
              )}
            </SettingsRow>
          );
        })}
        <SettingsRow label={t("settings.editor.colors.reset")}>
          <Button
            size="xs"
            variant="default"
            onClick={() => resetFields(CHROME_ROWS.map((row) => row.field))}
          >
            {t("settings.editor.colors.resetAction")}
          </Button>
        </SettingsRow>
      </SettingsSection>
    </>
  );
}
