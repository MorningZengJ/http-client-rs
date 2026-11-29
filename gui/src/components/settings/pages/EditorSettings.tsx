import { useTranslation } from "react-i18next";
import { SettingsSection, SettingsSwitch } from "../primitives";
import type { SectionProps } from "./sectionProps";

export function EditorSettings({ draft, patch }: SectionProps) {
  const { t } = useTranslation();
  return (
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
  );
}
