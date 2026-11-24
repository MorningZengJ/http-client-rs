import { useEffect, useState } from "react";
import { Button, Group, Modal, TextInput } from "@mantine/core";
import { useStore, type FileKind } from "../store";

const DEFAULT_NAMES: Record<FileKind, string> = {
  http: "requests.http",
  env: "http-client.env.json",
};

/**
 * Minimal IDEA-style "New File" dialog: a name input and Create/Cancel.
 * The file kind is fixed by the caller (folder ＋ creates `.http` files;
 * the Run-with menu creates environment files).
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
  kind: FileKind;
  opened: boolean;
  onClose: () => void;
}) {
  const createNewFile = useStore((s) => s.createNewFile);
  const defaultName = DEFAULT_NAMES[kind];
  const [name, setName] = useState(defaultName);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  // Reset every time the dialog opens.
  useEffect(() => {
    if (opened) {
      setName(defaultName);
      setError(null);
      setBusy(false);
    }
  }, [opened, defaultName]);

  async function submit() {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      const failure = await createNewFile(kind, dir, name);
      if (failure) {
        setError(failure);
        return;
      }
      onClose();
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal
      opened={opened}
      onClose={onClose}
      title={kind === "http" ? "New File" : "New Environment File"}
      centered
      size="sm"
      trapFocus
    >
      <TextInput
        label="Name"
        description={`Creates in ${dirName}`}
        value={name}
        data-autofocus
        onChange={(e) => {
          setName(e.currentTarget.value);
          setError(null);
        }}
        onKeyDown={(e) => {
          if (e.key === "Enter") void submit();
        }}
        error={error}
      />
      <Group justify="flex-end" mt="lg">
        <Button variant="default" onClick={onClose}>
          Cancel
        </Button>
        <Button loading={busy} onClick={() => void submit()}>
          Create
        </Button>
      </Group>
    </Modal>
  );
}
