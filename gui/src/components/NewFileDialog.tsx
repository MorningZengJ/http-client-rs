import { useEffect, useState } from "react";
import { Modal, TextInput } from "@mantine/core";
import {
  IconBox,
  IconBraces,
  IconCheck,
  IconCode,
  IconFileText,
  IconTags,
} from "@tabler/icons-react";
import { useTranslation } from "react-i18next";
import { useStore } from "../store";
import { HEADERS_EXTENSIONS, headersFileName, type HeadersExtension } from "../editor/fileLanguage";

/** Kinds this dialog offers — env files are created from the Run-with row. */
type DialogKind = "http" | "interceptor" | "headers";

const DEFAULT_NAMES: Record<DialogKind, string> = {
  http: "requests",
  interceptor: "auth",
  // Unused: header-rule files have a fixed name, only the format varies.
  headers: "",
};

const KINDS: {
  kind: DialogKind;
  labelKey: "newFile.http" | "newFile.interceptor" | "newFile.headers";
  hintKey: "newFile.description" | "newFile.interceptorDescription" | "newFile.headersDescription";
  Icon: typeof IconFileText;
  iconCls: string;
}[] = [
  {
    kind: "http",
    labelKey: "newFile.http",
    hintKey: "newFile.description",
    Icon: IconFileText,
    iconCls: "k-http",
  },
  {
    kind: "interceptor",
    labelKey: "newFile.interceptor",
    hintKey: "newFile.interceptorDescription",
    Icon: IconCode,
    iconCls: "k-interceptor",
  },
  {
    kind: "headers",
    labelKey: "newFile.headers",
    hintKey: "newFile.headersDescription",
    Icon: IconTags,
    iconCls: "k-headers",
  },
];

const KIND_TITLES: Record<
  DialogKind,
  "newFile.titleHttp" | "newFile.titleInterceptor" | "newFile.titleHeaders"
> = {
  http: "newFile.titleHttp",
  interceptor: "newFile.titleInterceptor",
  headers: "newFile.titleHeaders",
};

/**
 * Suffix choices for header-rule files. Labels are extensions, not
 * format names: `.yml` and `.yaml` are both YAML, and showing "YAML"
 * twice was the confusing part of the old segmented control.
 */
const FORMAT_META: Record<HeadersExtension, { label: string; Icon: typeof IconFileText }> = {
  yml: { label: ".yml", Icon: IconFileText },
  yaml: { label: ".yaml", Icon: IconFileText },
  json: { label: ".json", Icon: IconBraces },
  toml: { label: ".toml", Icon: IconBox },
};

const FORMATS = HEADERS_EXTENSIONS.map((value) => ({ value, ...FORMAT_META[value] }));

/**
 * IDEA-style "New File" popup (à la New Java Class): name field on
 * top, vertical file-kind list below, no buttons — Enter creates, Esc
 * or a click outside cancels. The name is typed without an extension;
 * the store appends the canonical one on create. A `/` in the name
 * creates intermediate directories.
 *
 * Header-rule files are the exception: their name is fixed
 * (`.headers.<ext>`), so the name field becomes a read-only preview
 * and a horizontal suffix row picks the extension. Arrow keys are
 * split by axis: ↑/↓ always changes the file kind, ←/→ changes the
 * suffix (only while the read-only header name is focused).
 */
export function NewFileDialog({
  dir,
  dirName,
  kind,
  opened,
  onClose,
}: {
  dir: string;
  dirName: string;
  kind: DialogKind;
  opened: boolean;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const createNewFile = useStore((s) => s.createNewFile);
  const [selectedKind, setSelectedKind] = useState<DialogKind>(kind);
  const defaultName = DEFAULT_NAMES[selectedKind];
  const isHeaders = selectedKind === "headers";
  const [name, setName] = useState(defaultName);
  const [format, setFormat] = useState<HeadersExtension>("yml");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  // Reset every time the dialog opens.
  useEffect(() => {
    if (opened) {
      setSelectedKind(kind);
      setName(DEFAULT_NAMES[kind]);
      setFormat("yml");
      setError(null);
      setBusy(false);
    }
  }, [opened, kind]);

  // Switching kinds in the dialog loads that kind's default name
  // and drops any stale inline error.
  useEffect(() => {
    if (opened) {
      setName(defaultName);
      setError(null);
    }
  }, [opened, defaultName]);

  async function submit() {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      const fileName = isHeaders ? headersFileName(format) : name;
      const failure = await createNewFile(selectedKind, dir, fileName);
      if (failure) {
        setError(failure);
        return;
      }
      onClose();
    } finally {
      setBusy(false);
    }
  }

  function moveKind(delta: number) {
    const idx = KINDS.findIndex((k) => k.kind === selectedKind);
    const next = (idx + delta + KINDS.length) % KINDS.length;
    setSelectedKind(KINDS[next].kind);
  }

  function moveFormat(delta: number) {
    const idx = FORMATS.findIndex((f) => f.value === format);
    const next = (idx + delta + FORMATS.length) % FORMATS.length;
    setFormat(FORMATS[next].value);
    setError(null);
  }

  // Focus stays in the name field: Enter creates, ↑/↓ moves the file
  // kind, and ←/→ moves the header suffix. Left/right are intercepted
  // only in header mode, where the field is read-only and has no caret
  // to move; editable names keep their native caret behavior.
  const keyDown = (e: React.KeyboardEvent<HTMLInputElement>) => {
    if (e.key === "Enter") {
      void submit();
    } else if (e.key === "ArrowDown") {
      e.preventDefault();
      moveKind(1);
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      moveKind(-1);
    } else if (isHeaders && e.key === "ArrowRight") {
      e.preventDefault();
      moveFormat(1);
    } else if (isHeaders && e.key === "ArrowLeft") {
      e.preventDefault();
      moveFormat(-1);
    }
  };

  return (
    <Modal
      opened={opened}
      onClose={onClose}
      centered
      size={440}
      trapFocus
      withCloseButton
      closeButtonProps={{
        size: "sm",
        "aria-label": t("common.close"),
        title: t("common.closeDialog"),
      }}
      overlayProps={{ backgroundOpacity: 0.55 }}
      title={
        <div className="newfile-heading">
          <span>{t(KIND_TITLES[selectedKind])}</span>
          <span className="newfile-dir" title={dir}>
            {dirName}/
          </span>
        </div>
      }
      classNames={{
        content: "newfile-modal",
        header: "newfile-header",
        title: "newfile-title",
        body: "newfile-body",
        close: "newfile-close",
        overlay: "newfile-overlay",
      }}
    >
      <div className="newfile-form">
        <TextInput
          label={t("newFile.name")}
          value={isHeaders ? headersFileName(format) : name}
          readOnly={isHeaders}
          data-autofocus
          onChange={(e) => {
            if (isHeaders) return;
            setName(e.currentTarget.value);
            setError(null);
          }}
          onKeyDown={keyDown}
          error={error}
          classNames={{
            root: "newfile-field",
            label: "newfile-label",
            input: "newfile-input",
            error: "newfile-error",
          }}
        />

        {isHeaders && (
          <div className="newfile-formats" role="group" aria-label={t("newFile.format")}>
            {FORMATS.map(({ value, label, Icon }) => (
              <button
                key={value}
                type="button"
                className={`newfile-chip${format === value ? " is-selected" : ""}`}
                aria-pressed={format === value}
                // Keep focus in the Name field so Enter always creates.
                onMouseDown={(e) => e.preventDefault()}
                onClick={() => {
                  setFormat(value);
                  setError(null);
                }}
              >
                <Icon size={14} strokeWidth={1.75} aria-hidden="true" />
                <span>{label}</span>
              </button>
            ))}
          </div>
        )}

        <div className={`newfile-kinds${isHeaders ? " has-divider" : ""}`}>
          {KINDS.map(({ kind: k, labelKey, hintKey, Icon, iconCls }) => (
            <button
              key={k}
              type="button"
              className={`newfile-row${k === selectedKind ? " is-current" : ""}`}
              aria-current={k === selectedKind ? "true" : undefined}
              title={t(hintKey, { dir: dirName })}
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => setSelectedKind(k)}
            >
              <Icon
                size={14}
                strokeWidth={1.75}
                className={`newfile-row-icon ${iconCls}`}
                aria-hidden="true"
              />
              <span className="newfile-row-label">{t(labelKey)}</span>
              {k === selectedKind && (
                <IconCheck
                  size={12}
                  strokeWidth={2}
                  className="newfile-row-check"
                  aria-hidden="true"
                />
              )}
            </button>
          ))}
        </div>
      </div>
    </Modal>
  );
}
