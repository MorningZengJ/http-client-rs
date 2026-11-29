import { Textarea } from "@mantine/core";
import { useTranslation } from "react-i18next";
import { OutputRuleTree } from "../OutputRuleTree";
import {
  SettingsPathPicker,
  SettingsRow,
  SettingsSection,
  SettingsSwitch,
  stTextarea,
} from "../primitives";
import type { SectionProps } from "./sectionProps";

export function WorkspaceSettings({
  draft,
  patchResponseOutput,
  ignoredText,
  setIgnoredText,
}: SectionProps & {
  ignoredText: string;
  setIgnoredText: (value: string) => void;
}) {
  const { t } = useTranslation();
  const output = draft.response_output;

  return (
    <>
      <SettingsSection
        title={t("settings.workspace.output.title")}
        hint={t("settings.workspace.output.hint")}
      >
        <SettingsSwitch
          label={t("settings.workspace.output.enable")}
          description={t("settings.workspace.output.enableDescription")}
          checked={output.enabled}
          onChange={(checked) => patchResponseOutput({ enabled: checked })}
        />
        <SettingsRow
          stacked
          label={t("settings.workspace.output.dirLabel")}
          description={t("settings.workspace.output.dirDescription")}
        >
          <SettingsPathPicker
            value={output.dir}
            onChange={(dir) => patchResponseOutput({ dir })}
            placeholder={t("settings.workspace.output.placeholder")}
            inputLabel={t("settings.workspace.output.dirLabel")}
            browseLabel={t("settings.workspace.output.browse")}
            clearLabel={t("settings.workspace.output.clear")}
          />
        </SettingsRow>
      </SettingsSection>

      <SettingsSection
        title={t("settings.workspace.rules.title")}
        hint={t("settings.workspace.rules.hint")}
      >
        <OutputRuleTree
          rules={output.rules}
          defaultDir={output.dir}
          onChange={(rules) => patchResponseOutput({ rules })}
        />
      </SettingsSection>

      <SettingsSection
        title={t("settings.workspace.title")}
        hint={t("settings.workspace.hint")}
      >
        <Textarea
          rows={6}
          value={ignoredText}
          {...stTextarea}
          onChange={(event) => setIgnoredText(event.currentTarget.value)}
        />
      </SettingsSection>
    </>
  );
}
