import { useState } from "react";
import { Button, CheckIcon, Select } from "@mantine/core";
import {
  IconBraces,
  IconFileImport,
  IconPlayerPlay,
  IconPlus,
} from "@tabler/icons-react";
import { isTauri } from "@tauri-apps/api/core";
import { useTranslation } from "react-i18next";
import { activeTab, useStore } from "../store";
import { parentDir } from "../path";
import { ImportDialog } from "./ImportDialog";

/** Sentinel option that creates (or opens) the directory's env file. */
const NEW_ENV = "__new_env__";

/**
 * Editor toolbar under the tab strip (IDEA's "Run with:" row): the
 * active tab's environment selector plus the orange Run all button.
 * Single requests run from the gutter ▶ or Ctrl+Enter (run at cursor);
 * saving is automatic (debounced), Ctrl+S flushes.
 */
export function EditorToolbar() {
  const { t } = useTranslation();
  const tab = useStore(activeTab);
  const running = useStore((s) => s.running);
  const setActiveEnv = useStore((s) => s.setActiveEnv);
  const runAll = useStore((s) => s.runAll);
  const newEnvironmentFile = useStore((s) => s.newEnvironmentFile);
  const [importOpen, setImportOpen] = useState(false);

  if (!tab) return null;

  const isHttp = tab.kind === "http";
  const desktop = isTauri();
  const requestCount = tab.requests.length;
  const runDisabled = !isHttp || running || requestCount === 0;
  const dir = parentDir(tab.path);

  const envData = [
    ...tab.environments.map((env) => ({ value: env, label: env })),
    { value: NEW_ENV, label: t("toolbar.newEnv") },
  ];

  return (
    <div className="editor-toolbar">
      {isHttp && (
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
      )}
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
          setActiveEnv(value);
        }}
        // Always reachable for .http tabs — even with no environments
        // yet, the "New environment file" entry must stay clickable.
        disabled={!isHttp}
        w={180}
      />
      <span className="toolbar-spacer" />
      <Button
        className="btn-run"
        size="xs"
        leftSection={<IconPlayerPlay size={13} />}
        onClick={() => void runAll()}
        disabled={runDisabled}
      >
        {t("toolbar.runAll")}
      </Button>
      <ImportDialog
        opened={importOpen}
        onClose={() => setImportOpen(false)}
      />
    </div>
  );
}
