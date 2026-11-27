import { useEffect, useState } from "react";
import { Modal, Stack, TextInput } from "@mantine/core";
import { IconCode, IconFileText } from "@tabler/icons-react";
import { useTranslation } from "react-i18next";
import { useStore } from "../store";

/** Kinds this dialog offers — env files are created from the Run-with row. */
type DialogKind = "http" | "interceptor";

const DEFAULT_NAMES: Record<DialogKind, string> = {
  http: "requests",
  interceptor: "auth",
};

const KINDS: {
  kind: DialogKind;
  labelKey: "newFile.http" | "newFile.interceptor";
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
];

const KIND_TITLES: Record<
  DialogKind,
  "newFile.titleHttp" | "newFile.titleInterceptor"
> = {
  http: "newFile.titleHttp",
  interceptor: "newFile.titleInterceptor",
};

/**
 * IDEA-style "New File" popup (à la New Java Class): name field on
 * top, file-kind list below, no buttons — Enter creates, Esc or a
 * click outside cancels. The name is typed without an extension; the
 * store appends the canonical one on create. A `/` in the name
 * creates intermediate directories.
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
  const description =
    selectedKind === "interceptor"
      ? t("newFile.interceptorDescription", { dir: dirName })
      : t("newFile.description", { dir: dirName });
  const [name, setName] = useState(defaultName);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  // Reset every time the dialog opens.
  useEffect(() => {
    if (opened) {
      setSelectedKind(kind);
      setName(DEFAULT_NAMES[kind]);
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
      const failure = await createNewFile(selectedKind, dir, name);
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
        <TextInput
          label={t("newFile.name")}
          description={description}
          value={name}
          data-autofocus
          onChange={(e) => {
            setName(e.currentTarget.value);
            setError(null);
          }}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              void submit();
            } else if (e.key === "ArrowDown") {
              e.preventDefault();
              moveSelection(1);
            } else if (e.key === "ArrowUp") {
              e.preventDefault();
              moveSelection(-1);
            }
          }}
          error={error}
        />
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
