import { Button, Group, Text } from "@mantine/core";
import { IconDownload } from "@tabler/icons-react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { useTranslation } from "react-i18next";
import { useUpdates } from "../../../updates";
import {
  SettingsRow,
  SettingsSection,
  SettingsStatus,
  SettingsSwitch,
} from "../primitives";
import type { SectionProps } from "./sectionProps";

const RELEASES_URL =
  "https://github.com/MorningZengJ/http-client-rs/releases";

async function openReleases(): Promise<void> {
  try {
    await openUrl(RELEASES_URL);
  } catch {
    window.open(RELEASES_URL, "_blank", "noopener");
  }
}

/**
 * Update settings: current version + last check, the automatic-check /
 * automatic-download switches (saved with the rest of the draft), and
 * the manual actions. Check results live in the dedicated update store
 * so the status bar/banner stay in sync.
 */
export function UpdateSettings({ draft, patch }: SectionProps) {
  const { t, i18n } = useTranslation();
  const phase = useUpdates((s) => s.phase);
  const currentVersion = useUpdates((s) => s.currentVersion);
  const info = useUpdates((s) => s.info);
  const progress = useUpdates((s) => s.progress);
  const error = useUpdates((s) => s.error);
  const lastCheckedAt = useUpdates((s) => s.lastCheckedAt);
  const skippedVersion = useUpdates((s) => s.skippedVersion);
  const checkNow = useUpdates((s) => s.checkNow);
  const openDialog = useUpdates((s) => s.openDialog);

  const busy =
    phase === "checking" ||
    phase === "downloading" ||
    phase === "downloaded" ||
    phase === "installing";
  const percent =
    progress?.total && progress.total > 0
      ? Math.min(100, Math.round((progress.downloaded / progress.total) * 100))
      : null;

  const status = (() => {
    switch (phase) {
      case "checking":
        return t("updates.checking");
      case "up-to-date":
        return t("updates.upToDate", { version: currentVersion ?? "?" });
      case "available":
        return t("updates.available", { version: info?.version ?? "?" });
      case "downloading":
        return percent != null
          ? t("updates.downloading", { percent })
          : t("updates.downloadingUnknown");
      case "downloaded":
        return t("updates.downloaded", { version: info?.version ?? "?" });
      case "installing":
        return t("updates.installing");
      case "error":
        return t("updates.checkFailed", { error: error ?? "?" });
      default:
        return skippedVersion
          ? t("updates.skipped", { version: skippedVersion })
          : t("updates.neverChecked");
    }
  })();

  return (
    <>
      <SettingsSection title={t("settings.updates.versionTitle")}>
        <SettingsRow
          label={t("settings.updates.currentVersion")}
          description={
            lastCheckedAt
              ? t("updates.lastChecked", {
                  time: new Date(lastCheckedAt).toLocaleTimeString(
                    i18n.language,
                  ),
                })
              : undefined
          }
        >
          <Group gap="sm" wrap="nowrap">
            <Text ff="var(--font-mono)" fz={13}>
              v{currentVersion ?? "—"}
            </Text>
            {(phase === "available" || phase === "downloaded") && (
              <Button
                size="xs"
                variant="subtle"
                onClick={openDialog}
              >
                {t("settings.updates.viewUpdate")}
              </Button>
            )}
            <Button
              size="xs"
              variant="light"
              loading={phase === "checking"}
              disabled={busy}
              onClick={() => void checkNow()}
            >
              {t("settings.updates.checkNow")}
            </Button>
          </Group>
        </SettingsRow>
        <SettingsStatus tone={phase === "error" ? "error" : "muted"}>
          {status}
        </SettingsStatus>
      </SettingsSection>

      <SettingsSection title={t("settings.updates.behaviorTitle")}>
        <SettingsSwitch
          label={t("updates.autoCheck")}
          description={t("updates.autoCheckHint")}
          checked={draft.auto_check_updates}
          onChange={(checked) => patch({ auto_check_updates: checked })}
        />
        <SettingsSwitch
          label={t("updates.autoDownload")}
          description={t("updates.autoDownloadHint")}
          checked={draft.auto_download_updates}
          onChange={(checked) => patch({ auto_download_updates: checked })}
        />
      </SettingsSection>

      <SettingsSection
        title={t("settings.updates.releaseTitle")}
        hint={t("settings.updates.releaseHint")}
      >
        <Button
          size="xs"
          variant="light"
          leftSection={<IconDownload size={13} />}
          onClick={() => void openReleases()}
        >
          {t("settings.updates.openReleases")}
        </Button>
      </SettingsSection>
    </>
  );
}
