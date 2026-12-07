import { useState } from "react";
import { Button, CheckIcon, Group, Modal, Select, Stack, Text, TextInput } from "@mantine/core";
import {
  IconBraces,
  IconFileImport,
  IconPlayerPlay,
  IconPlus,
  IconRepeat,
} from "@tabler/icons-react";
import { isTauri } from "@tauri-apps/api/core";
import { useTranslation } from "react-i18next";
import { useShallow } from "zustand/react/shallow";
import { activeTabMeta, tabMeta, useStore, type OpenTab } from "../store";
import { parentDir } from "../path";
import { ImportDialog } from "./ImportDialog";

/** Sentinel option that creates (or opens) the directory's env file. */
const NEW_ENV = "__new_env__";

/**
 * Editor toolbar under the tab strip (IDEA's "Run with:" row): the
 * environment selector, import entry and the orange Run all button for
 * `.http` tabs; a single "Run script" button for interceptor tabs
 * (standalone preview — no request under test). Env and other tabs
 * hide the whole row. Single requests run from the gutter ▶ or
 * Ctrl+Enter (run at cursor); saving is automatic (debounced), Ctrl+S
 * flushes.
 *
 * Split windows pass their own active tab (`tab`) so each pane's toolbar
 * operates on the file that pane shows, not on whichever file happens to
 * be globally focused.
 */
export function EditorToolbar({ tab: tabProp }: { tab?: OpenTab | null }) {
  const { t } = useTranslation();
  const storeTab = useStore(useShallow(activeTabMeta));
  const tab = tabProp !== undefined ? tabMeta(tabProp) : storeTab;
  const running = useStore((s) => s.running);
  const setActiveEnv = useStore((s) => s.setActiveEnv);
  const runAll = useStore((s) => s.runAll);
  const runScript = useStore((s) => s.runScript);
  const newEnvironmentFile = useStore((s) => s.newEnvironmentFile);
  const [importOpen, setImportOpen] = useState(false);
  const [iterateOpen, setIterateOpen] = useState(false);
  const [iterateVar, setIterateVar] = useState("");

  if (!tab) return null;

  if (tab.kind === "interceptor") {
    return (
      <div className="editor-toolbar">
        <span className="run-with">{t("toolbar.scriptPreview")}</span>
        <span className="toolbar-spacer" />
        <Button
          className="btn-run"
          size="xs"
          leftSection={<IconPlayerPlay size={13} />}
          onClick={() => void runScript()}
          disabled={running}
        >
          {t("toolbar.runScript")}
        </Button>
      </div>
    );
  }

  if (tab.kind !== "http") return null;

  const desktop = isTauri();
  const requestCount = tab.requests.length;
  const runDisabled = running || requestCount === 0;
  const dir = parentDir(tab.path);

  const envData = [
    ...tab.environments.map((env) => ({ value: env, label: env })),
    { value: NEW_ENV, label: t("toolbar.newEnv") },
  ];

  return (
    <div className="editor-toolbar">
      <Button
        className="btn-ghost"
        variant="default"
        leftSection={<IconFileImport size={13} />}
        onClick={() => setImportOpen(true)}
        disabled={!desktop}
        title={desktop ? undefined : t("import.desktopOnly")}
      >
        {t("import.button")}
      </Button>
      <span className="run-with">{t("toolbar.runWith")}</span>
      <Select
        className="env-select"
        placeholder={t("toolbar.placeholder")}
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
            // Direct create + open — no name prompt (IDEA-style).
            void newEnvironmentFile(dir);
            return; // keep the current selection in the closed select
          }
          setActiveEnv(value, tab.path);
        }}
        // Reachable even with no environments: the "New environment file"
        // entry must stay clickable.
        w={180}
      />
      <span className="toolbar-spacer" />
      <Button
        className="btn-ghost"
        variant="default"
        size="xs"
        leftSection={<IconRepeat size={13} />}
        onClick={() => setIterateOpen(true)}
        disabled={runDisabled}
        title={t("toolbar.iterateHint")}
      >
        {t("toolbar.iterate")}
      </Button>
      <Button
        className="btn-run"
        size="xs"
        leftSection={<IconPlayerPlay size={13} />}
        onClick={() => void runAll()}
        disabled={runDisabled}
      >
        {t("toolbar.runAll")}
      </Button>
      <ImportDialog opened={importOpen} onClose={() => setImportOpen(false)} />
      <Modal
        opened={iterateOpen}
        onClose={() => setIterateOpen(false)}
        title={t("toolbar.iterateTitle")}
        centered
      >
        <Stack gap="sm">
          <Text size="xs" c="dimmed">
            {t("toolbar.iterateHint")}
          </Text>
          <TextInput
            label={t("toolbar.iterateVariable")}
            placeholder="items"
            value={iterateVar}
            autoFocus
            onChange={(event) => setIterateVar(event.currentTarget.value)}
          />
          <Group justify="flex-end" gap="xs">
            <Button variant="default" size="xs" onClick={() => setIterateOpen(false)}>
              {t("common.cancel")}
            </Button>
            <Button
              className="btn-run"
              size="xs"
              disabled={iterateVar.trim() === ""}
              onClick={() => {
                setIterateOpen(false);
                void runAll(iterateVar.trim());
              }}
            >
              {t("toolbar.iterateRun")}
            </Button>
          </Group>
        </Stack>
      </Modal>
    </div>
  );
}
