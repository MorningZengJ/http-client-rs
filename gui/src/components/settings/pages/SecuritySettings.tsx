import { Alert, Text } from "@mantine/core";
import { Trans, useTranslation } from "react-i18next";
import { SettingsSection, SettingsSwitch } from "../primitives";
import type { SectionProps } from "./sectionProps";

export function SecuritySettings({ draft, patch }: SectionProps) {
  const { t } = useTranslation();
  return (
    <SettingsSection title={t("settings.security.title")}>
      <SettingsSwitch
        label={t("settings.security.trustAll")}
        checked={draft.trust_all_certs}
        onChange={(checked) => patch({ trust_all_certs: checked })}
      />
      <Alert
        className="settings-alert"
        color="red"
        variant="light"
        title={t("settings.security.warningTitle")}
        classNames={{ title: "st-alert-title" }}
      >
        {t("settings.security.warningBody")}
      </Alert>
      <Text size="sm" c="dimmed">
        <Trans
          i18nKey="settings.security.insecureNote"
          components={{ code: <code /> }}
        />
      </Text>
    </SettingsSection>
  );
}
