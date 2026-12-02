import { useEffect, useState } from "react";
import { Modal, SegmentedControl, Stack, TextInput } from "@mantine/core";
import { IconCode, IconFileText, IconTags } from "@tabler/icons-react";
import { useTranslation } from "react-i18next";
import { useStore } from "../store";
import {
  HEADERS_EXTENSIONS,
  headersFileName,
  type HeadersExtension,
} from "../editor/fileLanguage";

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
  Icon: typeof IconFileText;
  iconCls: string;
}[] = [
  {
    kind: "http",
    labelKey: "newFile.http",
    Icon: IconFileText,
    iconCls: "k-http",
  },
  {
    kind: "interceptor",
    labelKey: "newFile.interceptor",
    Icon: IconCode,
    iconCls: "k-interceptor",
  },
  {
    kind: "headers",
    labelKey: "newFile.headers",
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

/** Format label per extension, as shown by the status bar. */
const FORMAT_LABELS: Record<HeadersExtension, string> = {
  yml: "YAML",
  yaml: "YAML",
  json: "JSON",
  toml: "TOML",
};

/**
 * IDEA-style "New File" popup (à la New Java Class): name field on
 * top, file-kind list below, no buttons — Enter creates, Esc or a
 * click outside cancels. The name is typed without an extension; the
 * store appends the canonical one on create. A `/` in the name
 * creates intermediate directories.
 *
 * Header-rule files are the exception: their name is fixed
 * (`.headers.<ext>`), so the name field becomes a format picker.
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
  const description = isHeaders
    ? t("newFile.headersDescription", { dir: dirName })
    : selectedKind === "interceptor"
      ? t("newFile.interceptorDescription", { dir: dirName })
      : t("newFile.description", { dir: dirName });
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

  function moveSelection(delta: number) {
    const idx = KINDS.findIndex((k) => k.kind === selectedKind);
    const next = (idx + delta + KINDS.length) % KINDS.length;
    setSelectedKind(KINDS[next].kind);
  }

  // Same handler on both text fields: Enter creates, ↑/↓ move the kind
  // selection. The header-rule name field is read-only but focusable,
  // so it keeps the identical keyboard model without extra wiring.
  const keyDown = (e: React.KeyboardEvent<HTMLInputElement>) => {
    if (e.key === "Enter") {
      void submit();
    } else if (e.key === "ArrowDown") {
      e.preventDefault();
      moveSelection(1);
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      moveSelection(-1);
    }
  };

  return (
    <Modal
      opened={opened}
      onClose={onClose}
      title={t(KIND_TITLES[selectedKind])}
      withCloseButton={false}
      centered
      size="sm"
      trapFocus
    >
      <Stack gap="sm">
        {isHeaders ? (
          <>
            {/* Fixed file name, shown read-only; only the format varies. */}
            <TextInput
              label={t("newFile.name")}
              description={description}
              value={headersFileName(format)}
              readOnly
              data-autofocus
              onKeyDown={keyDown}
              error={error}
            />
            <SegmentedControl
              fullWidth
              className="st-segment"
              classNames={{ label: "st-segment-item" }}
              value={format}
              onChange={(value) => {
                setFormat(value as HeadersExtension);
                setError(null);
              }}
              data={HEADERS_EXTENSIONS.map((ext) => ({
                value: ext,
                label: FORMAT_LABELS[ext],
              }))}
            />
          </>
        ) : (
          <TextInput
            label={t("newFile.name")}
            description={description}
            value={name}
            data-autofocus
            onChange={(e) => {
              setName(e.currentTarget.value);
              setError(null);
            }}
            onKeyDown={keyDown}
            error={error}
          />
        )}
        <div className="newfile-kinds">
          {KINDS.map(({ kind: k, labelKey, Icon, iconCls }) => (
            <button
              key={k}
              type="button"
              className={`newfile-kind${k === selectedKind ? " selected" : ""}`}
              // Keep focus in the Name field so Enter always creates.
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => setSelectedKind(k)}
            >
              <Icon size={16} className={`newfile-kind-icon ${iconCls}`} />
              <span>{t(labelKey)}</span>
            </button>
          ))}
        </div>
      </Stack>
    </Modal>
  );
}
