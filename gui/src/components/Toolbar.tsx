import { useRef } from "react";
import { Button, Select, Alert, Text } from "@mantine/core";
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
  const requestCount = useStore((s) => s.requests.length);
  const openPath = useStore((s) => s.openPath);
  const setActiveEnv = useStore((s) => s.setActiveEnv);
  const runSelected = useStore((s) => s.runSelected);
  const runAll = useStore((s) => s.runAll);
  const save = useStore((s) => s.save);
  const clearError = useStore((s) => s.clearError);

  const openingRef = useRef(false);

  async function handleOpen() {
    if (openingRef.current) return;
    openingRef.current = true;
    try {
      const selected = await openDialog({
        multiple: false,
        filters: [{ name: "HTTP request files", extensions: ["http", "rest"] }],
      });
      if (typeof selected === "string") {
        await openPath(selected);
      }
    } finally {
      openingRef.current = false;
    }
  }

  return (
    <>
      <header className="command-bar">
        <span className="brand">httpc</span>

        {fileName && (
          <span className="file-chip" title={fileName}>
            <span className="name">{fileName}</span>
            {dirty && (
              <span className="dirty" title="Unsaved changes">
                •
              </span>
            )}
          </span>
        )}

        <span className="bar-spacer" />

        <div className="bar-actions">
          <Select
            className="env-select"
            placeholder="environment"
            allowDeselect
            data={environments}
            value={activeEnv}
            onChange={setActiveEnv}
            disabled={environments.length === 0}
            visibleFrom="xs"
          />
          <Button
            className="btn-run"
            onClick={() => void runSelected()}
            disabled={!hasFile || running}
            loading={running}
          >
            Run
          </Button>
          <Button
            className="btn-ghost"
            variant="default"
            onClick={() => void runAll()}
            disabled={!hasFile || running || requestCount === 0}
          >
            Run all
          </Button>
          <Button
            className="btn-ghost"
            variant="default"
            onClick={() => void save()}
            disabled={!hasFile || !dirty}
          >
            Save
          </Button>
        </div>

        <Button
          className="btn-ghost"
          variant="default"
          onClick={() => void handleOpen()}
        >
          Open…
        </Button>
      </header>

      {error && (
        <Alert
          color="red"
          variant="filled"
          className="error-banner"
          withCloseButton
          onClose={clearError}
          title="Request failed"
        >
          <Text size="xs" style={{ whiteSpace: "pre-wrap" }}>
            {error}
          </Text>
        </Alert>
      )}
    </>
  );
}
