import { useEffect } from "react";
import { ActionIcon, Alert, Text } from "@mantine/core";
import { IconX } from "@tabler/icons-react";
import { useTranslation } from "react-i18next";
import { MAX_VISIBLE_BANNERS, useNotifications, type NotificationEntry } from "../notifications";
import { Hint } from "./Hint";

/** Warnings are transient; errors stay until the user closes them. */
const WARNING_AUTO_CLOSE_MS = 5000;

function Banner({ entry, onClose }: { entry: NotificationEntry; onClose: (id: string) => void }) {
  const { t } = useTranslation();
  useEffect(() => {
    if (entry.level !== "warning") return;
    // `entry.at` resets the countdown when a coalesced repeat refreshes
    // the entry. The timer starts on mount, i.e. when a queued banner
    // actually becomes visible.
    const timer = window.setTimeout(() => onClose(entry.id), WARNING_AUTO_CLOSE_MS);
    return () => window.clearTimeout(timer);
  }, [entry.at, entry.id, entry.level, onClose]);

  return (
    <Alert
      color={entry.level === "error" ? "red" : "orange"}
      variant="filled"
      className="notify-banner"
      withCloseButton={false}
      title={entry.title}
      role={entry.level === "error" ? "alert" : "status"}
    >
      <Hint label={t("common.dismissHint")}>
        <ActionIcon
          className="notify-banner-close"
          variant="subtle"
          color="gray"
          size="sm"
          aria-label={t("common.dismiss")}
          onClick={() => onClose(entry.id)}
        >
          <IconX size={14} />
        </ActionIcon>
      </Hint>
      {entry.detail != null && (
        <Text size="xs" className="notify-banner-detail">
          {entry.detail}
        </Text>
      )}
    </Alert>
  );
}

/**
 * Bottom-right floating banner queue. Only the first
 * MAX_VISIBLE_BANNERS entries of `bannerIds` render; older banners sit
 * on top so a new one pushes the stack upward. Closing one (auto for
 * warnings, manual for errors) promotes the next queued entry.
 */
export function NotificationBanners() {
  const entries = useNotifications((s) => s.entries);
  const bannerIds = useNotifications((s) => s.bannerIds);
  const closeBanner = useNotifications((s) => s.closeBanner);

  const visible = bannerIds
    .slice(0, MAX_VISIBLE_BANNERS)
    .map((id) => entries.find((entry) => entry.id === id))
    .filter((entry): entry is NotificationEntry => entry != null);

  if (visible.length === 0) return null;
  return (
    <div className="notify-banners">
      {visible.map((entry) => (
        <Banner key={entry.id} entry={entry} onClose={closeBanner} />
      ))}
    </div>
  );
}
