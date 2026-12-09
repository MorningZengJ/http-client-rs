import { useState } from "react";
import { Button, Group, Modal, SegmentedControl, Stack, Text } from "@mantine/core";
import { useTranslation } from "react-i18next";
import { api } from "../../../api";
import { LANGUAGES, type UiLanguage } from "../../../i18n/languages";
import type { ImportAppendPosition } from "../../../types";
import {
  SettingsNumberInput,
  SettingsRow,
  SettingsSection,
  SettingsSelect,
  SettingsStatus,
  SettingsSwitch,
} from "../primitives";
import type { SectionProps } from "./sectionProps";
import { Hint } from "../../Hint";

/** "Clear cache" action with inline feedback. */
function ScriptCacheControl() {
  const { t } = useTranslation();
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{ text: string; error: boolean } | null>(null);
  return (
    <Group gap="xs" wrap="nowrap">
      {message && (
        <SettingsStatus tone={message.error ? "error" : "success"}>{message.text}</SettingsStatus>
      )}
      <Hint label={t("settings.general.cache.clear")}>
        <Button
          size="xs"
          variant="default"
          loading={busy}
          onClick={async () => {
            setBusy(true);
            setMessage(null);
            try {
              await api.clearScriptCache();
              setMessage({ text: t("settings.general.cache.cleared"), error: false });
            } catch (error) {
              setMessage({ text: String(error).slice(0, 80), error: true });
            } finally {
              setBusy(false);
            }
          }}
        >
          {t("settings.general.cache.clear")}
        </Button>
      </Hint>
    </Group>
  );
}

export function GeneralSettings({ draft, patch }: SectionProps) {
  const { t } = useTranslation();
  const [execConfirmOpen, setExecConfirmOpen] = useState(false);
  const languageValue =
    draft.language === "auto" || LANGUAGES.some((entry) => entry.code === draft.language)
      ? draft.language
      : "auto";

  return (
    <>
      <SettingsSection title={t("settings.general.language.title")}>
        <SettingsRow
          label={t("settings.general.language.label")}
          description={t("settings.general.language.description")}
        >
          <SettingsSelect
            label={t("settings.general.language.label")}
            value={languageValue}
            data={[
              { label: t("settings.general.language.auto"), value: "auto" },
              ...LANGUAGES.map((entry) => ({
                label: entry.nativeName,
                value: entry.code,
              })),
            ]}
            onChange={(value) => patch({ language: (value || "auto") as UiLanguage })}
          />
        </SettingsRow>
      </SettingsSection>

      <SettingsSection title={t("settings.general.timing.title")}>
        <SettingsRow
          label={t("settings.general.timeout.label")}
          description={t("settings.general.timeout.description")}
        >
          <SettingsNumberInput
            label={t("settings.general.timeout.label")}
            value={draft.request_timeout_secs}
            min={1}
            max={600}
            onChange={(value) => patch({ request_timeout_secs: value })}
          />
        </SettingsRow>
        <SettingsRow
          label={t("settings.general.scriptTimeout.label")}
          description={t("settings.general.scriptTimeout.description")}
        >
          <SettingsNumberInput
            label={t("settings.general.scriptTimeout.label")}
            value={draft.script_timeout_secs}
            min={1}
            max={300}
            onChange={(value) => patch({ script_timeout_secs: value })}
          />
        </SettingsRow>
        <SettingsRow
          label={t("settings.general.idleSave.label")}
          description={t("settings.general.idleSave.description")}
        >
          <SettingsNumberInput
            label={t("settings.general.idleSave.label")}
            value={draft.auto_save_idle_secs}
            min={0}
            max={3600}
            step={5}
            onChange={(value) => patch({ auto_save_idle_secs: value })}
          />
        </SettingsRow>
      </SettingsSection>

      <SettingsSection
        title={t("settings.general.interceptors.title")}
        hint={t("settings.general.interceptors.hint")}
      >
        <SettingsSwitch
          label={t("settings.general.interceptors.enable")}
          description={t("settings.general.interceptors.enableDescription")}
          checked={draft.interceptors_enabled}
          onChange={(checked) => patch({ interceptors_enabled: checked })}
        />
        <SettingsSwitch
          label={t("settings.general.interceptors.scriptDebug")}
          description={t("settings.general.interceptors.scriptDebugDescription")}
          checked={draft.script_debug}
          onChange={(checked) => patch({ script_debug: checked })}
        />
        <SettingsSwitch
          label={t("settings.general.interceptors.scriptExec")}
          description={t("settings.general.interceptors.scriptExecDescription")}
          checked={draft.script_exec_enabled}
          onChange={(checked) => {
            if (checked) setExecConfirmOpen(true);
            else patch({ script_exec_enabled: false });
          }}
        />
        <SettingsRow
          label={t("settings.general.cache.title")}
          description={t("settings.general.cache.description")}
        >
          <ScriptCacheControl />
        </SettingsRow>
      </SettingsSection>

      <Modal
        opened={execConfirmOpen}
        onClose={() => setExecConfirmOpen(false)}
        title={t("settings.general.interceptors.scriptExecConfirmTitle")}
        closeButtonProps={{ "aria-label": t("common.close"), title: t("common.closeDialog") }}
        centered
      >
        <Stack gap="md">
          <Text size="sm">{t("settings.general.interceptors.scriptExecConfirmBody")}</Text>
          <Group justify="flex-end" gap="xs">
            <Button variant="default" size="xs" onClick={() => setExecConfirmOpen(false)}>
              {t("common.cancel")}
            </Button>
            <Button
              color="red"
              size="xs"
              onClick={() => {
                patch({ script_exec_enabled: true });
                setExecConfirmOpen(false);
              }}
            >
              {t("settings.general.interceptors.scriptExecConfirmAction")}
            </Button>
          </Group>
        </Stack>
      </Modal>

      <SettingsSection
        title={t("settings.general.importAppend.title")}
        hint={t("settings.general.importAppend.hint")}
      >
        <div className="settings-control-block">
          <SegmentedControl
            fullWidth
            className="st-segment"
            classNames={{ label: "st-segment-item" }}
            value={draft.import_append_position}
            onChange={(value) => patch({ import_append_position: value as ImportAppendPosition })}
            data={[
              { label: t("settings.general.importAppend.tail"), value: "tail" },
              { label: t("settings.general.importAppend.head"), value: "head" },
            ]}
          />
        </div>
      </SettingsSection>
    </>
  );
}
