import { Button, Group, Progress, Text } from "@mantine/core";
import { IconDownload, IconX } from "@tabler/icons-react";
import { useTranslation } from "react-i18next";
import { formatBytes } from "../format";
import { useUpdates } from "../updates";

/**
 * Neutral, persistent update notice (top-right). Deliberately separate
 * from the notification log: update prompts need an action button and
 * must not light the error lamp or disappear like warnings.
 */
export function UpdateBanner() {
  const { t } = useTranslation();
  const phase = useUpdates((s) => s.phase);
  const info = useUpdates((s) => s.info);
  const progress = useUpdates((s) => s.progress);
  const dialogOpen = useUpdates((s) => s.dialogOpen);
  const dismissedVersion = useUpdates((s) => s.dismissedVersion);
  const later = useUpdates((s) => s.later);
  const openDialog = useUpdates((s) => s.openDialog);

  const visible =
    !!info &&
    (phase === "available" ||
      phase === "downloading" ||
      phase === "downloaded") &&
    !dialogOpen &&
    info.version !== dismissedVersion;
  if (!visible || !info) return null;

  const percent =
    progress?.total && progress.total > 0
      ? Math.min(100, Math.round((progress.downloaded / progress.total) * 100))
      : null;

  const title =
    phase === "downloaded"
      ? t("updates.bannerReady", { version: info.version })
      : phase === "downloading"
        ? t("updates.bannerDownloading", { version: info.version })
        : t("updates.bannerAvailable", { version: info.version });

  return (
    <aside className="update-banner" role="status" aria-live="polite">
      <div className="update-banner-head">
        <IconDownload size={16} className="update-banner-icon" />
        <div className="update-banner-title">{title}</div>
        <button
          type="button"
          className="update-banner-close"
          aria-label={t("updates.later")}
          title={t("updates.later")}
          onClick={later}
        >
          <IconX size={14} />
        </button>
      </div>

      {phase === "downloading" && (
        <div className="update-banner-progress">
          <Progress value={percent ?? 100} animated size="xs" />
          <Text size="xs" c="dimmed">
            {percent != null
              ? t("updates.downloading", { percent })
              : t("updates.downloadingUnknown")}
            {progress ? ` · ${formatBytes(progress.downloaded)}` : ""}
          </Text>
        </div>
      )}

      <Group gap="xs" justify="flex-end" mt={10}>
        <Button size="xs" variant="subtle" onClick={later}>
          {t("updates.later")}
        </Button>
        <Button size="xs" onClick={openDialog}>
          {phase === "downloaded"
            ? t("updates.reviewInstall")
            : t("updates.viewDetails")}
        </Button>
      </Group>
    </aside>
  );
}
