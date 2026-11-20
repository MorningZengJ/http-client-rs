import { useRef } from "react";
import { Button, Group, Select, Text, Alert } from "@mantine/core";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { useStore } from "../store";

export function Toolbar() {
  const fileName = useStore((s) => s.fileName);
  const dirty = useStore((s) => s.dirty);
  const environments = useStore((s) => s.environments);
  const activeEnv = useStore((s) => s.activeEnv);
  const running = useStore((s) => s.running);
  const error = useStore((s) => s.error);
  const hasFile = useStore((s) => s.filePath !== null);
  const openPath = useStore((s) => s.openPath);
  const setActiveEnv = useStore((s) => s.setActiveEnv);
  const runSelected = useStore((s) => s.runSelected);
  const runAll = useStore((s) => s.runAll);
  const save = useStore((s) => s.save);
  const clearError = useStore((s) => s.clearError);
  const requestCount = useStore((s) => s.requests.length);

  const openRef = useRef(false);

  async function handleOpen() {
    if (openRef.current) return;
    openRef.current = true;
    try {
      const selected = await openDialog({
        multiple: false,
        filters: [{ name: "HTTP request files", extensions: ["http", "rest"] }],
      });
      if (typeof selected === "string") {
        await openPath(selected);
      }
    } finally {
      openRef.current = false;
    }
  }

  return (
    <div className="toolbar">
      <Group gap="sm" wrap="nowrap" style={{ flex: 1, minWidth: 0 }}>
        <Button size="xs" variant="default" onClick={() => void handleOpen()}>
          Open…
        </Button>
        {fileName && (
          <Text size="sm" truncate title={fileName}>
            {fileName}
            {dirty && <span className="dirty-dot" title="Unsaved changes">●</span>}
          </Text>
        )}
      </Group>

      <Group gap="xs" wrap="nowrap">
        <Select
          size="xs"
          allowDeselect
          placeholder="environment"
          data={environments}
          value={activeEnv}
          onChange={setActiveEnv}
          disabled={environments.length === 0}
          w={160}
          comboboxProps={{ withinPortal: false }}
        />
        <Button
          size="xs"
          onClick={() => void runSelected()}
          disabled={!hasFile || running}
          loading={running}
        >
          Run
        </Button>
        <Button
          size="xs"
          variant="light"
          onClick={() => void runAll()}
          disabled={!hasFile || running || requestCount === 0}
        >
          Run All
        </Button>
        <Button
          size="xs"
          variant="subtle"
          onClick={() => void save()}
          disabled={!hasFile || !dirty}
        >
          Save
        </Button>
      </Group>

      {error && (
        <Alert
          color="red"
          variant="filled"
          className="toolbar-error"
          withCloseButton
          onClose={clearError}
          title="Error"
        >
          <Text size="xs" style={{ whiteSpace: "pre-wrap" }}>
            {error}
          </Text>
        </Alert>
      )}
    </div>
  );
}
