import { useEffect, useState } from "react";
import { Button, Text } from "@mantine/core";
import { IconBrandGithub } from "@tabler/icons-react";
import { getTauriVersion } from "@tauri-apps/api/app";
import { isTauri } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { useTranslation } from "react-i18next";
import { version as reactVersion } from "react";
import { useUpdates } from "../../../updates";
import {
  SettingsRow,
  SettingsSection,
} from "../primitives";

const REPOSITORY_URL = "https://github.com/MorningZengJ/http-client-rs";

async function openRepository(): Promise<void> {
  try {
    await openUrl(REPOSITORY_URL);
  } catch {
    window.open(REPOSITORY_URL, "_blank", "noopener");
  }
}

/**
 * About: the real, runtime-observable stack. The Rust core lives in the
 * same Cargo workspace as the app, whose version is kept equal to
 * `gui/package.json` by `scripts/check-version-consistency.mjs`, so the
 * app version is the honest Rust workspace version; anything not
 * reachable from the runtime is shown as a dash rather than invented.
 */
export function AboutSettings() {
  const { t } = useTranslation();
  const currentVersion = useUpdates((s) => s.currentVersion);
  const [tauriVersion, setTauriVersion] = useState<string | null>(null);

  useEffect(() => {
    if (!isTauri()) return;
    let cancelled = false;
    void getTauriVersion()
      .then((version: string) => {
        if (!cancelled) setTauriVersion(version);
      })
      .catch(() => {
        /* version unavailable: the row shows a dash */
      });
    return () => {
      cancelled = true;
    };
  }, []);

  const version = currentVersion ?? "—";

  return (
    <>
      <div className="settings-about-hero">
        <div className="settings-about-mark" aria-hidden="true">
          httpc
        </div>
        <div>
          <div className="settings-about-name">{t("settings.about.appName")}</div>
          <div className="settings-about-tagline">
            {t("settings.about.tagline")}
          </div>
        </div>
      </div>

      <SettingsSection title={t("settings.about.versionSection")}>
        <SettingsRow label={t("settings.about.appVersion")}>
          <Text ff="var(--font-mono)">v{version}</Text>
        </SettingsRow>
        <SettingsRow label={t("settings.about.tauriVersion")}>
          <Text ff="var(--font-mono)">v{tauriVersion ?? "—"}</Text>
        </SettingsRow>
        <SettingsRow label={t("settings.about.reactVersion")}>
          <Text ff="var(--font-mono)">v{reactVersion}</Text>
        </SettingsRow>
        <SettingsRow label={t("settings.about.rustCore")}>
          <Text ff="var(--font-mono)">v{version}</Text>
        </SettingsRow>
      </SettingsSection>

      <SettingsSection title={t("settings.about.projectSection")}>
        <SettingsRow label={t("settings.about.repository")}>
          <Button
            size="xs"
            variant="light"
            leftSection={<IconBrandGithub size={13} />}
            onClick={() => void openRepository()}
          >
            {t("settings.about.openRepository")}
          </Button>
        </SettingsRow>
        <SettingsRow label={t("settings.about.license")}>
          <Text ff="var(--font-mono)">MIT OR Apache-2.0</Text>
        </SettingsRow>
      </SettingsSection>
    </>
  );
}
