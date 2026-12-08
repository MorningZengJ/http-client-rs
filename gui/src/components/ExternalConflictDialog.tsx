import { lazy, Suspense, useEffect, useRef, useState } from "react";
import { Button, Group, Modal, Stack, Text } from "@mantine/core";
import { DiffEditor, type Monaco } from "@monaco-editor/react";
import { useTranslation } from "react-i18next";
import { useStore } from "../store";
import { languageIdForPath } from "../editor/fileLanguage";
import { notify } from "../notifications";

/** Stable model URIs so the preview models can be disposed after unmount. */
const diffModelPath = (path: string, side: "original" | "modified") =>
  `inmemory://conflict/${encodeURIComponent(path)}/${side}`;

// The manual merge view mounts a DiffEditor over the editor runtime;
// load it only when the user asks for it.
const MergePanel = lazy(() =>
  import("./MergePanel").then((module) => ({ default: module.MergePanel })),
);

type View = "prompt" | "preview" | "manual";

/**
 * Conflict prompt for a file that changed on disk while its buffer has
 * unsaved edits. One modal shows the head of the store's queue; resolving
 * it advances to the next conflict (or closes the dialog).
 *
 * Smart merge is offered only when diff3 resolves cleanly; otherwise the
 * three-pane manual panel is offered. A deleted file only offers keeping
 * the buffer (the next save recreates it) or closing the tab.
 */
export function ExternalConflictDialog() {
  const { t } = useTranslation();
  const conflicts = useStore((state) => state.conflicts);
  const resolveReload = useStore((state) => state.resolveConflictReload);
  const resolveKeep = useStore((state) => state.resolveConflictKeep);
  const resolveClose = useStore((state) => state.resolveConflictClose);
  const applyMerged = useStore((state) => state.applyMergedContent);
  const conflict = conflicts[0] ?? null;

  const [view, setView] = useState<View>("prompt");
  const [busy, setBusy] = useState(false);
  const monacoRef = useRef<Monaco | null>(null);

  // A new file or a new disk revision always restarts at the prompt.
  useEffect(() => {
    setView("prompt");
    setBusy(false);
  }, [conflict?.path, conflict?.diskContent]);

  // The preview keeps its models across unmount (the wrapper would dispose
  // them before the diff widget resets, which Monaco reports as an error).
  // Dispose them on the next task, once the widget is gone.
  const previewPath = view === "preview" ? (conflict?.path ?? null) : null;
  useEffect(() => {
    if (previewPath === null) return;
    const paths = [diffModelPath(previewPath, "original"), diffModelPath(previewPath, "modified")];
    return () => {
      setTimeout(() => {
        const monaco = monacoRef.current;
        if (!monaco) return;
        for (const path of paths) {
          const uri = monaco.Uri.parse(path);
          monaco.editor.getModel(uri)?.dispose();
        }
      }, 0);
    };
  }, [previewPath]);

  if (!conflict) return null;

  const deleted = conflict.diskContent === null;
  const canSmart = !deleted && conflict.merged !== null;
  const canManual = !deleted && conflict.merged === null && !conflict.mergeUnavailable;

  const reload = async () => {
    setBusy(true);
    try {
      await resolveReload(conflict.path);
    } finally {
      setBusy(false);
    }
  };

  const apply = async (merged: string) => {
    setBusy(true);
    try {
      const result = await applyMerged(conflict.path, merged);
      if (result === "buffer-changed") {
        notify({
          level: "info",
          title: t("conflict.bufferChangedTitle"),
          detail: conflict.fileName,
          source: t("source.file"),
        });
      } else if (result === "disk-changed") {
        notify({
          level: "warning",
          title: t("conflict.diskChangedTitle"),
          detail: conflict.fileName,
          source: t("source.file"),
        });
      }
      setView("prompt");
    } finally {
      setBusy(false);
    }
  };

  const modalTitle =
    view === "prompt"
      ? t("conflict.title")
      : view === "preview"
        ? t("conflict.previewTitle")
        : undefined;

  return (
    <Modal
      opened
      onClose={() => undefined}
      withCloseButton={false}
      closeOnClickOutside={false}
      closeOnEscape={false}
      fullScreen={view === "manual"}
      size={view === "prompt" ? "md" : "90%"}
      centered={view !== "manual"}
      title={modalTitle}
      overlayProps={{ backgroundOpacity: 0.55, blur: 2 }}
      data-testid="conflict-dialog"
    >
      {view === "prompt" && (
        <Stack gap="sm">
          <Text size="sm">
            {deleted
              ? t("conflict.deletedMessage", { file: conflict.fileName })
              : t("conflict.message", { file: conflict.fileName })}
          </Text>
          {!deleted && conflict.mergeUnavailable && (
            <Text size="xs" c="dimmed">
              {t("conflict.tooLarge")}
            </Text>
          )}
          <Group justify="flex-end" gap="xs" mt="xs">
            {!deleted && (
              <Button
                size="xs"
                variant="default"
                onClick={() => void reload()}
                disabled={busy}
                data-testid="conflict-reload"
              >
                {t("conflict.reload")}
              </Button>
            )}
            <Button
              size="xs"
              variant="default"
              onClick={() => resolveKeep(conflict.path)}
              disabled={busy}
              data-testid="conflict-keep"
            >
              {deleted ? t("conflict.keepRecreate") : t("conflict.keep")}
            </Button>
            {canSmart && (
              <Button
                size="xs"
                variant="light"
                onClick={() => setView("preview")}
                disabled={busy}
                data-testid="conflict-smart"
              >
                {t("conflict.smartMerge")}
              </Button>
            )}
            {canManual && (
              <Button
                size="xs"
                variant="light"
                color="orange"
                onClick={() => setView("manual")}
                disabled={busy}
                data-testid="conflict-manual"
              >
                {t("conflict.manualMerge")}
              </Button>
            )}
            {deleted && (
              <Button
                size="xs"
                color="red"
                variant="light"
                onClick={() => resolveClose(conflict.path)}
                disabled={busy}
                data-testid="conflict-close-tab"
              >
                {t("conflict.closeTab")}
              </Button>
            )}
          </Group>
        </Stack>
      )}

      {view === "preview" && (
        <Stack gap="sm">
          <Text size="xs" c="dimmed">
            {t("conflict.previewHint")}
          </Text>
          <DiffEditor
            original={conflict.bufferContent}
            modified={conflict.merged ?? ""}
            originalModelPath={diffModelPath(conflict.path, "original")}
            modifiedModelPath={diffModelPath(conflict.path, "modified")}
            keepCurrentOriginalModel
            keepCurrentModifiedModel
            beforeMount={(monaco) => {
              monacoRef.current = monaco;
            }}
            language={languageIdForPath(conflict.path)}
            theme="httpc-dark"
            height="60vh"
            options={{
              readOnly: true,
              originalEditable: false,
              renderSideBySide: true,
              minimap: { enabled: false },
              automaticLayout: true,
              wordWrap: "on",
              scrollBeyondLastLine: false,
              fontSize: 12,
            }}
          />
          <Group justify="flex-end" gap="xs">
            <Button
              size="xs"
              variant="default"
              onClick={() => setView("prompt")}
              disabled={busy}
              data-testid="conflict-preview-cancel"
            >
              {t("conflict.cancel")}
            </Button>
            <Button
              size="xs"
              onClick={() => void apply(conflict.merged ?? "")}
              loading={busy}
              disabled={conflict.merged === null}
              data-testid="conflict-preview-apply"
            >
              {t("conflict.applyMerge")}
            </Button>
          </Group>
        </Stack>
      )}

      {view === "manual" && conflict.diskContent !== null && (
        <Suspense
          fallback={
            <Text size="sm" c="dimmed">
              {t("editor.loading")}
            </Text>
          }
        >
          <MergePanel
            path={conflict.path}
            base={conflict.baseContent}
            ours={conflict.bufferContent}
            theirs={conflict.diskContent}
            busy={busy}
            onApply={(merged) => void apply(merged)}
            onCancel={() => setView("prompt")}
          />
        </Suspense>
      )}
    </Modal>
  );
}
