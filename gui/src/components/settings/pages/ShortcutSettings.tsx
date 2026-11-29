import { Button, Text } from "@mantine/core";
import { useTranslation } from "react-i18next";
import { formatBinding } from "../../../editor/shortcuts";
import type { AppSettings } from "../../../types";
import {
  SettingsRow,
  SettingsSection,
  SettingsStatus,
} from "../primitives";
import { KeyBindingInput } from "../widgets";
import type { SectionProps } from "./sectionProps";

const BINDINGS = [
  { field: "run_request_key", labelKey: "settings.shortcuts.runRequest" },
  { field: "run_all_key", labelKey: "settings.shortcuts.runAll" },
  { field: "trigger_suggest_key", labelKey: "settings.shortcuts.suggest" },
  { field: "format_key", labelKey: "settings.shortcuts.format" },
] as const;

type BindingField = (typeof BINDINGS)[number]["field"];

/** Factory defaults, mirroring `AppSettings::default()` (see the README). */
const DEFAULTS: Record<BindingField, string> = {
  run_request_key: "ctrl+enter",
  run_all_key: "ctrl+alt+enter",
  trigger_suggest_key: "alt+/",
  format_key: "ctrl+alt+l",
};

export function ShortcutSettings({ draft, patch }: SectionProps) {
  const { t } = useTranslation();

  // A binding claimed by more than one command is a conflict.
  const counts = new Map<string, number>();
  for (const entry of BINDINGS) {
    const value = draft[entry.field];
    if (!value) continue;
    counts.set(value, (counts.get(value) ?? 0) + 1);
  }
  const rows = BINDINGS.map((entry) => {
    const value = draft[entry.field];
    return {
      entry,
      value,
      conflict: (value && (counts.get(value) ?? 0) > 1) || false,
    };
  });
  const conflicting = rows.filter((row) => row.conflict);

  return (
    <SettingsSection title={t("settings.shortcuts.title")}>
      {rows.map((row) => (
        <SettingsRow key={row.entry.field} label={t(row.entry.labelKey)}>
          <KeyBindingInput
            value={row.value}
            onChange={(binding) =>
              patch({
                [row.entry.field]: binding,
              } as Partial<AppSettings>)
            }
          />
        </SettingsRow>
      ))}

      {conflicting.length > 0 && (
        <SettingsStatus tone="warning">
          {conflicting
            .map((row) =>
              t("settings.shortcuts.conflict", {
                binding: formatBinding(row.value),
              }),
            )
            .join(" · ")}
        </SettingsStatus>
      )}

      <div style={{ marginTop: 8 }}>
        <Button
          size="xs"
          variant="light"
          onClick={() =>
            patch({
              run_request_key: DEFAULTS.run_request_key,
              run_all_key: DEFAULTS.run_all_key,
              trigger_suggest_key: DEFAULTS.trigger_suggest_key,
              format_key: DEFAULTS.format_key,
            })
          }
        >
          {t("settings.shortcuts.restoreDefaults")}
        </Button>
      </div>

      <Text size="sm" c="dimmed">
        {t("settings.shortcuts.fixed")}
      </Text>
    </SettingsSection>
  );
}
