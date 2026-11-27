import { Button, Group, Modal, Stack, Text } from "@mantine/core";
import {
  IconAlertTriangle,
  IconFileText,
  IconFolder,
} from "@tabler/icons-react";
import { useTranslation } from "react-i18next";

export interface DeleteCandidate {
  path: string;
  name: string;
  isDir: boolean;
}

interface DeleteConfirmDialogProps {
  opened: boolean;
  items: DeleteCandidate[];
  affectedTabs: { name: string; dirty: boolean }[];
  busy: boolean;
  error: string | null;
  onCancel: () => void;
  onConfirm: () => void;
}

/**
 * Presentational confirmation for moving workspace items to the
 * Recycle Bin. The owning panel snapshots the items when it opens, so a
 * background rescan cannot mutate the list mid-confirmation.
 */
export function DeleteConfirmDialog({
  opened,
  items,
  affectedTabs,
  busy,
  error,
  onCancel,
  onConfirm,
}: DeleteConfirmDialogProps) {
  const { t } = useTranslation();
  const visible = items.slice(0, 8);
  const dirtyCount = affectedTabs.filter((tab) => tab.dirty).length;

  return (
    <Modal
      opened={opened}
      onClose={() => {
        if (!busy) onCancel();
      }}
      title={t("workspace.deleteTitle", { count: items.length })}
      centered
      size="md"
      withCloseButton={false}
      closeOnClickOutside={!busy}
      closeOnEscape={!busy}
      trapFocus
    >
      <Stack gap="sm">
        <Text size="sm" c="dimmed">
          {t("workspace.deleteNote", { count: items.length })}
        </Text>

        <div className="delete-list">
          {visible.map((item) => (
            <div key={item.path} className="delete-item" title={item.path}>
              {item.isDir ? (
                <IconFolder size={14} aria-hidden />
              ) : (
                <IconFileText size={14} aria-hidden />
              )}
              <span className="delete-name">{item.name}</span>
              {item.isDir && (
                <span className="delete-note">
                  {t("workspace.deleteAllContents")}
                </span>
              )}
            </div>
          ))}
          {items.length > visible.length && (
            <div className="delete-more">
              {t("workspace.deleteMore", {
                count: items.length - visible.length,
              })}
            </div>
          )}
        </div>

        {affectedTabs.length > 0 && (
          <div className="delete-warning">
            <IconAlertTriangle size={14} aria-hidden />
            <span>
              {t(
                dirtyCount > 0
                  ? "workspace.deleteTabsDirty"
                  : "workspace.deleteTabsClosed",
                { count: affectedTabs.length },
              )}
            </span>
          </div>
        )}

        {error && (
          <Text size="sm" style={{ whiteSpace: "pre-wrap" }} c="red">
            {error}
          </Text>
        )}

        <Group justify="flex-end" gap="xs">
          <Button
            variant="default"
            onClick={onCancel}
            disabled={busy}
            data-autofocus
          >
            {t("common.cancel")}
          </Button>
          <Button color="red" onClick={onConfirm} loading={busy}>
            {t("common.delete")}
          </Button>
        </Group>
      </Stack>
    </Modal>
  );
}
