import { useState } from "react";
import { Button, CheckIcon, Menu, Select } from "@mantine/core";
import {
  IconBraces,
  IconChevronDown,
  IconPlayerPlay,
  IconPlus,
} from "@tabler/icons-react";
import { activeTab, useStore } from "../store";
import { parentDir } from "../path";
import { NewFileDialog } from "./NewFileDialog";

/** Sentinel option that opens the new-environment-file dialog. */
const NEW_ENV = "__new_env__";

/**
 * Editor toolbar under the tab strip (IDEA's "Run with:" row): the
 * active tab's environment selector plus the orange Run split button —
 * Run fires the request at the cursor, the caret lists every request
 * in the file (plus Run all). Single requests also run from the
 * gutter ▶; saving is automatic (debounced), Ctrl+S flushes.
 */
export function EditorToolbar({ runAtCursor }: { runAtCursor: () => void }) {
  const tab = useStore(activeTab);
  const running = useStore((s) => s.running);
  const setActiveEnv = useStore((s) => s.setActiveEnv);
  const selectRequest = useStore((s) => s.selectRequest);
  const runSelected = useStore((s) => s.runSelected);
  const runAll = useStore((s) => s.runAll);
  const [envDialogOpen, setEnvDialogOpen] = useState(false);

  if (!tab) return null;

  const isHttp = tab.kind === "http";
  const requestCount = tab.requests.length;
  const runDisabled = !isHttp || running || requestCount === 0;
  const dir = parentDir(tab.path);
  const dirName = dir.split(/[\\/]/).pop() ?? dir;

  const envData = [
    ...tab.environments.map((env) => ({ value: env, label: env })),
    { value: NEW_ENV, label: "New environment file…" },
  ];

  return (
    <div className="editor-toolbar">
      <span className="run-with">Run with:</span>
      <Select
        className="env-select"
        placeholder="environment"
        allowDeselect
        size="xs"
        data={envData}
        value={tab.activeEnv}
        leftSection={<IconBraces size={14} />}
        renderOption={({ option, checked }) => (
          <span style={{ display: "flex", alignItems: "center", gap: 7 }}>
            {option.value === NEW_ENV ? (
              <IconPlus size={13} />
            ) : checked ? (
              <CheckIcon size={12} />
            ) : null}
            {option.label}
          </span>
        )}
        onChange={(value) => {
          if (value === NEW_ENV) {
            setEnvDialogOpen(true);
            return; // keep the current selection in the closed select
          }
          setActiveEnv(value);
        }}
        // Always reachable for .http tabs — even with no environments
        // yet, the "New environment file" entry must stay clickable.
        disabled={!isHttp}
        w={180}
      />
      {isHttp && (
        <NewFileDialog
          dir={dir}
          dirName={dirName}
          kind="env"
          opened={envDialogOpen}
          onClose={() => setEnvDialogOpen(false)}
        />
      )}
      <span className="toolbar-spacer" />
      <div className="run-split">
        <Button
          className="btn-run"
          size="xs"
          leftSection={<IconPlayerPlay size={13} />}
          onClick={runAtCursor}
          disabled={runDisabled}
        >
          Run
        </Button>
        <Menu position="bottom-end" width={260} withinPortal>
          <Menu.Target>
            <button
              type="button"
              className="btn-run-caret"
              disabled={runDisabled}
              aria-label="Run menu"
            >
              <IconChevronDown size={12} />
            </button>
          </Menu.Target>
          <Menu.Dropdown>
            {requestCount === 0 ? (
              <Menu.Item disabled>No requests in this file</Menu.Item>
            ) : (
              tab.requests.map((request, i) => (
                <Menu.Item
                  key={request.index}
                  leftSection={
                    <span className="menu-method">{request.method}</span>
                  }
                  onClick={() => {
                    selectRequest(i);
                    void runSelected();
                  }}
                >
                  {`${i + 1}. ${request.name ?? request.url}`}
                </Menu.Item>
              ))
            )}
            {requestCount > 0 && <Menu.Divider />}
            {requestCount > 0 && (
              <Menu.Item
                leftSection={<IconPlayerPlay size={13} />}
                onClick={() => void runAll()}
              >
                Run all
              </Menu.Item>
            )}
          </Menu.Dropdown>
        </Menu>
      </div>
    </div>
  );
}
