import {
  Alert,
  Button,
  Group,
  Modal,
  Progress,
  ScrollArea,
  Stack,
  Text,
  Typography,
} from "@mantine/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import type { Components } from "react-markdown";
import ReactMarkdown from "react-markdown";
import { useTranslation } from "react-i18next";
import remarkBreaks from "remark-breaks";
import remarkGfm from "remark-gfm";
import { formatBytes } from "../format";
import { resolveUpdateNotes, useUpdates } from "../updates";

const RELEASES_URL =
  "https://github.com/MorningZengJ/http-client-rs/releases";

/** Schemes that may leave the webview; anything else stays plain text. */
function isExternalHref(href: string | undefined): href is string {
  if (!href) return false;
  try {
    const { protocol } = new URL(href);
    return (
      protocol === "http:" || protocol === "https:" || protocol === "mailto:"
    );
  } catch {
    return false;
  }
}

async function openExternal(url: string): Promise<void> {
  try {
    await openUrl(url);
  } catch {
    window.open(url, "_blank", "noopener");
  }
}

async function openReleases(): Promise<void> {
  await openExternal(RELEASES_URL);
}

/**
 * Release notes are remote content: react-markdown escapes raw HTML, and
 * links open in the system browser instead of navigating the webview.
 * GFM covers lists/tables/task lists from GitHub; breaks preserves the
 * one-line-per-item layout of hand-written notes.
 */
const markdownComponents: Components = {
  a({ href, children }) {
    if (!isExternalHref(href)) return <span>{children}</span>;
    return (
      <a
        href={href}
        onClick={(event) => {
          event.preventDefault();
          void openExternal(href);
        }}
      >
        {children}
      </a>
    );
  },
};

/**
 * Update details / progress / install confirmation. Store-driven so
 * the status bar and banner can open the same dialog. Installation is
 * never implicit: the user must reach the "Install and restart" step.
 */
export function UpdateDialog() {
  const { t, i18n } = useTranslation();
  const phase = useUpdates((s) => s.phase);
  const info = useUpdates((s) => s.info);
  const progress = useUpdates((s) => s.progress);
  const error = useUpdates((s) => s.error);
  const dialogOpen = useUpdates((s) => s.dialogOpen);
  const close = useUpdates((s) => s.closeDialog);
  const startDownload = useUpdates((s) => s.startDownload);
  const install = useUpdates((s) => s.install);
  const skipVersion = useUpdates((s) => s.skipVersion);
  const checkNow = useUpdates((s) => s.checkNow);

  const installing = phase === "installing";
  const checking = phase === "checking";
  const downloading = phase === "downloading";
  const downloaded = phase === "downloaded";
  const available = phase === "available";
  const dev = import.meta.env.DEV;
  const notes = info
    ? resolveUpdateNotes(info, i18n.resolvedLanguage ?? i18n.language)
    : null;

  const percent =
    progress?.total && progress.total > 0
      ? Math.min(100, Math.round((progress.downloaded / progress.total) * 100))
      : null;

  const date = info?.date ? new Date(info.date) : null;
  const published =
    date && !Number.isNaN(date.getTime())
      ? date.toLocaleDateString(i18n.language)
      : null;

  return (
    <Modal
      opened={dialogOpen}
      onClose={close}
      title={
        downloaded
          ? t("updates.readyTitle")
          : t("updates.availableTitle")
      }
      size="lg"
      centered
      zIndex={300}
      closeOnClickOutside={!installing}
      closeOnEscape={!installing}
      withCloseButton={!installing}
    >
      {!info ? (
        <Stack gap="sm">
          {error && <Alert color="red">{error}</Alert>}
          <Text size="sm" c="dimmed">
            {t("updates.noUpdate")}
          </Text>
          <Group justify="flex-end">
            <Button variant="subtle" onClick={close}>
              {t("updates.later")}
            </Button>
            <Button loading={checking} onClick={() => void checkNow()}>
              {t("updates.retryCheck")}
            </Button>
          </Group>
        </Stack>
      ) : (
        <Stack gap="sm">
          <Text size="sm">
            v{info.currentVersion} →{" "}
            <Text span fw={600} c="var(--lamp)">
              v{info.version}
            </Text>
          </Text>
          {published && (
            <Text size="xs" c="dimmed">
              {t("updates.published", { date: published })}
            </Text>
          )}

          <div className="update-notes">
            <Text size="xs" fw={600} mb={6}>
              {t("updates.releaseNotes")}
            </Text>
            <ScrollArea h={220} type="auto" offsetScrollbars>
              {notes?.trim() ? (
                <Typography className="update-notes-body">
                  <ReactMarkdown
                    remarkPlugins={[remarkGfm, remarkBreaks]}
                    components={markdownComponents}
                  >
                    {notes}
                  </ReactMarkdown>
                </Typography>
              ) : (
                <Text size="sm" className="update-notes-body">
                  {t("updates.noNotes")}
                </Text>
              )}
            </ScrollArea>
          </div>

          {(downloading || downloaded) && progress && (
            <div className="update-dialog-progress">
              <Progress
                value={
                  percent ??
                  (downloaded ? 100 : 0)
                }
                animated={downloading && percent == null}
                size="sm"
              />
              <Text size="xs" c="dimmed">
                {downloading
                  ? percent != null
                    ? t("updates.downloading", { percent })
                    : t("updates.downloadingUnknown")
                  : t("updates.downloaded", { version: info.version })}
                {progress.downloaded > 0
                  ? ` · ${formatBytes(progress.downloaded)}`
                  : ""}
              </Text>
            </div>
          )}

          {error && <Alert color="red">{error}</Alert>}
          {installing && (
            <Text size="sm" c="dimmed">
              {t("updates.installing")}
            </Text>
          )}
          {dev && (
            <Text size="xs" c="orange">
              {t("updates.devInstallBlocked")}
            </Text>
          )}

          <Group justify="space-between" mt={4}>
            <Button variant="subtle" size="xs" onClick={() => void openReleases()}>
              {t("updates.viewRelease")}
            </Button>
            <Group gap="xs">
              {(available || downloaded) && (
                <Button
                  variant="subtle"
                  onClick={() => void skipVersion()}
                  disabled={checking || installing}
                >
                  {t("updates.skip")}
                </Button>
              )}
              {available && (
                <Button
                  onClick={() => void startDownload()}
                  disabled={checking || installing}
                >
                  {error ? t("updates.retryDownload") : t("updates.download")}
                </Button>
              )}
              {downloaded && (
                <Button
                  onClick={() => void install()}
                  disabled={dev || installing}
                  title={dev ? t("updates.devInstallBlocked") : undefined}
                  loading={installing}
                >
                  {t("updates.install")}
                </Button>
              )}
              {installing && (
                <Button loading>{t("updates.installing")}</Button>
              )}
              <Button variant="subtle" onClick={close} disabled={installing}>
                {t("updates.later")}
              </Button>
            </Group>
          </Group>
        </Stack>
      )}
    </Modal>
  );
}
