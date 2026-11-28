import { useState, type Dispatch, type SetStateAction } from "react";
import {
  Alert,
  Button,
  Group,
  NumberInput,
  SegmentedControl,
  Select,
  Switch,
  Text,
  Textarea,
  TextInput,
} from "@mantine/core";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import { IconFolderOpen, IconPlugConnected } from "@tabler/icons-react";
import { Trans, useTranslation } from "react-i18next";
import { api } from "../../api";
import { LANGUAGES, type UiLanguage } from "../../i18n/languages";
import { useStore } from "../../store";
import { useUpdates } from "../../updates";
import { SKINS } from "../../skins";
import type {
  AppSettings,
  ImportAppendPosition,
  ProxyMode,
  ProxySettings,
  ResponseOutputSettings,
} from "../../types";
import { OutputRuleTree } from "./OutputRuleTree";
import { GroupCard, SettingsDivider, stField, stTextarea } from "./primitives";
import { KeyBindingInput, ProbeInstrument, SkinCard, type ProbeState } from "./widgets";

/** Everything a category panel needs; sections stay pure renders. */
export interface SectionProps {
  draft: AppSettings;
  patch: (next: Partial<AppSettings>) => void;
  patchProxy: (next: Partial<ProxySettings>) => void;
  patchResponseOutput: (next: Partial<ResponseOutputSettings>) => void;
  probe: ProbeState;
  setProbe: Dispatch<SetStateAction<ProbeState>>;
  runProbe: () => Promise<void>;
}

/**
 * Clamp a numeric field into `[min, max]` when it loses focus —
 * Mantine v9 dropped `clampOnBlur`, so range validation lives here
 * (typing stays free; the value settles before it can be saved).
 */
function clampOnBlur(min: number, max: number, apply: (value: number) => void) {
  return (event: { currentTarget: { value: string } }) => {
    const parsed = Number(event.currentTarget.value);
    const value = Number.isFinite(parsed) ? Math.round(parsed) : min;
    const clamped = Math.min(max, Math.max(min, value));
    event.currentTarget.value = String(clamped);
    apply(clamped);
  };
}

/** "clear cache" control with inline feedback (pure otherwise). */
function ScriptCacheControl() {
  const { t } = useTranslation();
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{ text: string; error: boolean } | null>(null);
  return (
    <Group gap="xs" wrap="nowrap">
      {message && (
        <Text size="xs" c={message.error ? "red" : "green"}>
          {message.text}
        </Text>
      )}
      <Button
        size="xs"
        variant="light"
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
    </Group>
  );
}

export function GeneralSection({ draft, patch }: SectionProps) {
  const { t } = useTranslation();
  const languageValue =
    draft.language === "auto" ||
    LANGUAGES.some((entry) => entry.code === draft.language)
      ? draft.language
      : "auto";
  return (
    <>
      <GroupCard
        title={t("settings.general.language.title")}
        hint={t("settings.general.language.description")}
      >
        <Select
          aria-label={t("settings.general.language.title")}
          data={[
            { label: t("settings.general.language.auto"), value: "auto" },
            ...LANGUAGES.map((entry) => ({
              label: entry.nativeName,
              value: entry.code,
            })),
          ]}
          value={languageValue}
          onChange={(value) =>
            patch({ language: (value ?? "auto") as UiLanguage })
          }
          allowDeselect={false}
          {...stField}
        />
      </GroupCard>
      <GroupCard title={t("settings.general.timing.title")}>
        <NumberInput
          label={t("settings.general.timeout.label")}
          description={t("settings.general.timeout.description")}
          value={draft.request_timeout_secs}
          min={1}
          max={600}
          {...stField}
          onBlur={clampOnBlur(1, 600, (value) => patch({ request_timeout_secs: value }))}
          onChange={(value) =>
            typeof value === "number" && patch({ request_timeout_secs: value })
          }
        />
        <SettingsDivider />
        <NumberInput
          label={t("settings.general.idleSave.label")}
          description={t("settings.general.idleSave.description")}
          value={draft.auto_save_idle_secs}
          min={0}
          max={3600}
          step={5}
          {...stField}
          onBlur={clampOnBlur(0, 3600, (value) =>
            patch({ auto_save_idle_secs: value }),
          )}
          onChange={(value) =>
            typeof value === "number" &&
            value >= 0 &&
            patch({ auto_save_idle_secs: value })
          }
        />
      </GroupCard>
      <GroupCard
        title={t("settings.general.interceptors.title")}
        hint={t("settings.general.interceptors.hint")}
      >
        <Switch
          classNames={{ label: "st-label" }}
          label={t("settings.general.interceptors.enable")}
          description={t("settings.general.interceptors.enableDescription")}
          checked={draft.interceptors_enabled}
          onChange={(event) => patch({ interceptors_enabled: event.currentTarget.checked })}
        />
        <SettingsDivider />
        <Group justify="space-between" wrap="nowrap">
          <div>
            <Text size="sm">{t("settings.general.cache.title")}</Text>
            <Text size="xs" c="dimmed">
              {t("settings.general.cache.description")}
            </Text>
          </div>
          <ScriptCacheControl />
        </Group>
      </GroupCard>
      <GroupCard
        title={t("settings.general.importAppend.title")}
        hint={t("settings.general.importAppend.hint")}
      >
        <SegmentedControl
          fullWidth
          className="st-segment"
          classNames={{ label: "st-segment-item" }}
          value={draft.import_append_position}
          onChange={(value) =>
            patch({ import_append_position: value as ImportAppendPosition })
          }
          data={[
            { label: t("settings.general.importAppend.tail"), value: "tail" },
            { label: t("settings.general.importAppend.head"), value: "head" },
          ]}
        />
      </GroupCard>
    </>
  );
}

export function AppearanceSection({ draft, patch }: SectionProps) {
  const { t } = useTranslation();
  const commitSkin = useStore((s) => s.commitSkin);
  return (
    <>
      <GroupCard
        title={t("settings.appearance.skin.title")}
        hint={t("settings.appearance.skin.hint")}
      >
        <div className="skin-picker">
          {SKINS.map((skin) => (
            <SkinCard
              key={skin.id}
              skin={skin}
              active={draft.skin === skin.id}
              onSelect={(id) => {
                patch({ skin: id });
                void commitSkin(id);
              }}
            />
          ))}
        </div>
      </GroupCard>
      <GroupCard title={t("settings.appearance.font.title")}>
        <TextInput
          label={t("settings.appearance.font.family")}
          description={t("settings.appearance.font.familyDescription")}
          value={draft.font_family}
          {...stField}
          onChange={(event) => patch({ font_family: event.currentTarget.value })}
        />
        <NumberInput
          label={t("settings.appearance.font.size")}
          value={draft.font_size}
          min={12}
          max={18}
          {...stField}
          onBlur={clampOnBlur(12, 18, (value) => patch({ font_size: value }))}
          onChange={(value) => typeof value === "number" && patch({ font_size: value })}
        />
      </GroupCard>
    </>
  );
}

export function EditorSection({ draft, patch }: SectionProps) {
  const { t } = useTranslation();
  return (
    <GroupCard title={t("settings.editor.behavior.title")}>
      <Switch
        classNames={{ label: "st-label" }}
        label={t("settings.editor.behavior.ignoreCase")}
        description={t("settings.editor.behavior.ignoreCaseDescription")}
        checked={draft.completion_ignore_case}
        onChange={(event) => patch({ completion_ignore_case: event.currentTarget.checked })}
      />
      <Switch
        classNames={{ label: "st-label" }}
        label={t("settings.editor.behavior.wordWrap")}
        checked={draft.word_wrap}
        onChange={(event) => patch({ word_wrap: event.currentTarget.checked })}
      />
    </GroupCard>
  );
}

export function ProxySection({
  draft,
  patchProxy,
  probe,
  setProbe,
  runProbe,
}: SectionProps) {
  const { t } = useTranslation();
  return (
    <>
      <GroupCard
        title={t("settings.proxy.mode.title")}
        hint={t("settings.proxy.mode.hint")}
      >
        <SegmentedControl
          fullWidth
          className="st-segment"
          classNames={{ label: "st-segment-item" }}
          value={draft.proxy.mode}
          onChange={(value) => patchProxy({ mode: value as ProxyMode })}
          data={[
            { label: t("settings.proxy.mode.system"), value: "system" },
            { label: t("settings.proxy.mode.direct"), value: "direct" },
            { label: t("settings.proxy.mode.manual"), value: "manual" },
          ]}
        />
      </GroupCard>

      {draft.proxy.mode === "manual" && (
        <GroupCard title={t("settings.proxy.manual.title")}>
          <Group align="flex-end" gap="sm">
            <Select
              label={t("settings.proxy.manual.protocol")}
              data={[
                { label: "HTTP", value: "http" },
                { label: "SOCKS5", value: "socks5" },
              ]}
              value={draft.proxy.manual.protocol}
              onChange={(value) =>
                patchProxy({
                  manual: {
                    ...draft.proxy.manual,
                    protocol: value === "socks5" ? "socks5" : "http",
                  },
                })
              }
              w={110}
              {...stField}
            />
            <TextInput
              label={t("settings.proxy.manual.host")}
              value={draft.proxy.manual.host}
              {...stField}
              onChange={(event) =>
                patchProxy({
                  manual: { ...draft.proxy.manual, host: event.currentTarget.value },
                })
              }
              style={{ flex: 1 }}
            />
            <NumberInput
              label={t("settings.proxy.manual.port")}
              value={draft.proxy.manual.port}
              min={1}
              max={65535}
              {...stField}
              onBlur={clampOnBlur(1, 65535, (value) =>
                patchProxy({ manual: { ...draft.proxy.manual, port: value } }),
              )}
              onChange={(value) =>
                typeof value === "number" &&
                patchProxy({ manual: { ...draft.proxy.manual, port: value } })
              }
              w={100}
            />
          </Group>
          <Group align="flex-end" gap="sm">
            <TextInput
              label={t("settings.proxy.manual.username")}
              value={draft.proxy.manual.username ?? ""}
              {...stField}
              onChange={(event) =>
                patchProxy({
                  manual: {
                    ...draft.proxy.manual,
                    username: event.currentTarget.value || null,
                  },
                })
              }
              style={{ flex: 1 }}
            />
            <TextInput
              label={t("settings.proxy.manual.password")}
              type="password"
              value={draft.proxy.manual.password ?? ""}
              {...stField}
              onChange={(event) =>
                patchProxy({
                  manual: {
                    ...draft.proxy.manual,
                    password: event.currentTarget.value || null,
                  },
                })
              }
              style={{ flex: 1 }}
            />
          </Group>
        </GroupCard>
      )}

      <GroupCard
        title={t("settings.proxy.test.title")}
        hint={t("settings.proxy.test.hint")}
      >
        <ProbeInstrument probe={probe} mode={draft.proxy.mode} />
        <div className="probe-row">
          <TextInput
            placeholder="https://example.com"
            aria-label={t("settings.proxy.test.addressAria")}
            value={probe.url}
            {...stField}
            style={{ flex: 1 }}
            onChange={(event) => {
              // Capture eagerly: React nulls currentTarget once the
              // handler returns, and the updater runs later.
              const url = event.currentTarget.value;
              setProbe((current) => ({ ...current, url, result: null, error: null }));
              // Keep the draft in lockstep: 保存 persists
              // draft.proxy.last_test_url, so an edit that never ran
              // through 测试连接 would otherwise be silently dropped.
              patchProxy({ last_test_url: url.trim() ? url : null });
            }}
          />
          <button
            type="button"
            className="st-probe-btn"
            disabled={probe.loading}
            onClick={() => void runProbe()}
          >
            <IconPlugConnected size={14} />
            {probe.loading
              ? t("settings.proxy.test.testing")
              : t("settings.proxy.test.test")}
          </button>
        </div>
        {probe.error && <div className="probe-error">{probe.error}</div>}
        {probe.result && !probe.result.success && probe.result.error && (
          <div className="probe-error">{probe.result.error}</div>
        )}
      </GroupCard>
    </>
  );
}

export function SecuritySection({ draft, patch }: SectionProps) {
  const { t } = useTranslation();
  return (
    <GroupCard title={t("settings.security.title")}>
      <Switch
        classNames={{ label: "st-label" }}
        label={t("settings.security.trustAll")}
        checked={draft.trust_all_certs}
        onChange={(event) => patch({ trust_all_certs: event.currentTarget.checked })}
      />
      <Alert
        className="settings-alert"
        color="red"
        variant="light"
        title={t("settings.security.warningTitle")}
        classNames={{ title: "st-alert-title" }}
      >
        {t("settings.security.warningBody")}
      </Alert>
      <Text size="sm" c="dimmed">
        <Trans
          i18nKey="settings.security.insecureNote"
          components={{ code: <code /> }}
        />
      </Text>
    </GroupCard>
  );
}

export function WorkspaceSection({
  draft,
  patchResponseOutput,
  ignoredText,
  setIgnoredText,
}: SectionProps & {
  ignoredText: string;
  setIgnoredText: (value: string) => void;
}) {
  const { t } = useTranslation();
  const output = draft.response_output;

  const browseDirectory = (apply: (path: string) => void) => {
    void openDialog({ directory: true, multiple: false })
      .then((selected) => {
        if (typeof selected === "string") apply(selected);
      })
      .catch(() => {
        // Dialog unavailable (browser/mock) — typing still works.
      });
  };

  return (
    <>
      <GroupCard
        title={t("settings.workspace.output.title")}
        hint={t("settings.workspace.output.hint")}
      >
        <Switch
          classNames={{ label: "st-label" }}
          label={t("settings.workspace.output.enable")}
          description={t("settings.workspace.output.enableDescription")}
          checked={output.enabled}
          onChange={(event) =>
            patchResponseOutput({ enabled: event.currentTarget.checked })
          }
        />
        <SettingsDivider />
        <TextInput
          label={t("settings.workspace.output.dirLabel")}
          description={t("settings.workspace.output.dirDescription")}
          placeholder={t("settings.workspace.output.placeholder")}
          value={output.dir}
          {...stField}
          onChange={(event) =>
            patchResponseOutput({ dir: event.currentTarget.value })
          }
        />
        <Group gap="xs">
          <Button
            size="xs"
            variant="default"
            leftSection={<IconFolderOpen size={14} />}
            onClick={() =>
              browseDirectory((dir) => patchResponseOutput({ dir }))
            }
          >
            {t("settings.workspace.output.browse")}
          </Button>
          <Button
            size="xs"
            variant="subtle"
            disabled={output.dir === ""}
            onClick={() => patchResponseOutput({ dir: "" })}
          >
            {t("settings.workspace.output.clear")}
          </Button>
        </Group>
      </GroupCard>

      <GroupCard
        title={t("settings.workspace.rules.title")}
        hint={t("settings.workspace.rules.hint")}
      >
        <OutputRuleTree
          rules={output.rules}
          defaultDir={output.dir}
          onChange={(rules) => patchResponseOutput({ rules })}
        />
      </GroupCard>

      <GroupCard
        title={t("settings.workspace.title")}
        hint={t("settings.workspace.hint")}
      >
        <Textarea
          rows={6}
          value={ignoredText}
          {...stTextarea}
          onChange={(event) => setIgnoredText(event.currentTarget.value)}
        />
      </GroupCard>
    </>
  );
}

export function ShortcutsSection({ draft, patch }: SectionProps) {
  const { t } = useTranslation();
  return (
    <GroupCard title={t("settings.shortcuts.title")}>
      <KeyBindingInput
        label={t("settings.shortcuts.runRequest")}
        value={draft.run_request_key}
        onChange={(binding) => patch({ run_request_key: binding })}
      />
      <KeyBindingInput
        label={t("settings.shortcuts.runAll")}
        value={draft.run_all_key}
        onChange={(binding) => patch({ run_all_key: binding })}
      />
      <KeyBindingInput
        label={t("settings.shortcuts.suggest")}
        value={draft.trigger_suggest_key}
        onChange={(binding) => patch({ trigger_suggest_key: binding })}
      />
      <KeyBindingInput
        label={t("settings.shortcuts.format")}
        value={draft.format_key}
        onChange={(binding) => patch({ format_key: binding })}
      />
      <Text size="sm" c="dimmed">
        {t("settings.shortcuts.fixed")}
      </Text>
    </GroupCard>
  );
}

const RELEASES_URL =
  "https://github.com/MorningZengJ/http-client-rs/releases";

async function openReleases(): Promise<void> {
  try {
    await openUrl(RELEASES_URL);
  } catch {
    window.open(RELEASES_URL, "_blank", "noopener");
  }
}

/**
 * Update settings: current version + last check, the automatic-check /
 * automatic-download switches (saved with the rest of the draft), and
 * the manual actions. Check results live in the dedicated update store
 * so the status bar/banner stay in sync.
 */
export function UpdatesSection({ draft, patch }: SectionProps) {
  const { t, i18n } = useTranslation();
  const phase = useUpdates((s) => s.phase);
  const currentVersion = useUpdates((s) => s.currentVersion);
  const info = useUpdates((s) => s.info);
  const progress = useUpdates((s) => s.progress);
  const error = useUpdates((s) => s.error);
  const lastCheckedAt = useUpdates((s) => s.lastCheckedAt);
  const skippedVersion = useUpdates((s) => s.skippedVersion);
  const checkNow = useUpdates((s) => s.checkNow);
  const openDialog = useUpdates((s) => s.openDialog);

  const busy =
    phase === "checking" ||
    phase === "downloading" ||
    phase === "downloaded" ||
    phase === "installing";
  const percent =
    progress?.total && progress.total > 0
      ? Math.min(100, Math.round((progress.downloaded / progress.total) * 100))
      : null;

  const status = (() => {
    switch (phase) {
      case "checking":
        return t("updates.checking");
      case "up-to-date":
        return t("updates.upToDate", { version: currentVersion ?? "?" });
      case "available":
        return t("updates.available", { version: info?.version ?? "?" });
      case "downloading":
        return percent != null
          ? t("updates.downloading", { percent })
          : t("updates.downloadingUnknown");
      case "downloaded":
        return t("updates.downloaded", { version: info?.version ?? "?" });
      case "installing":
        return t("updates.installing");
      case "error":
        return t("updates.checkFailed", { error: error ?? "?" });
      default:
        return skippedVersion
          ? t("updates.skipped", { version: skippedVersion })
          : t("updates.neverChecked");
    }
  })();

  return (
    <>
      <GroupCard title={t("settings.updates.versionTitle")}>
        <Group justify="space-between" align="center" wrap="nowrap">
          <div>
            <Text size="sm">
              {t("settings.updates.currentVersion")}:{" "}
              <Text span ff="var(--font-mono)">
                v{currentVersion ?? "—"}
              </Text>
            </Text>
            <Text size="xs" c="dimmed">
              {lastCheckedAt
                ? t("updates.lastChecked", {
                    time: new Date(lastCheckedAt).toLocaleTimeString(
                      i18n.language,
                    ),
                  })
                : t("updates.neverChecked")}
            </Text>
          </div>
          <Group gap="xs" wrap="nowrap">
            {(phase === "available" || phase === "downloaded") && (
              <Button size="xs" variant="subtle" onClick={openDialog}>
                {t("settings.updates.viewUpdate")}
              </Button>
            )}
            <Button
              size="xs"
              variant="light"
              loading={phase === "checking"}
              disabled={busy}
              onClick={() => void checkNow()}
            >
              {t("settings.updates.checkNow")}
            </Button>
          </Group>
        </Group>
        <SettingsDivider />
        <Text size="sm" c={phase === "error" ? "red" : "dimmed"}>
          {status}
        </Text>
        {skippedVersion && phase !== "idle" && (
          <Text size="xs" c="dimmed">
            {t("updates.skipped", { version: skippedVersion })}
          </Text>
        )}
      </GroupCard>

      <GroupCard title={t("settings.updates.behaviorTitle")}>
        <Switch
          checked={draft.auto_check_updates}
          onChange={(event) =>
            patch({ auto_check_updates: event.currentTarget.checked })
          }
          label={t("updates.autoCheck")}
          description={t("updates.autoCheckHint")}
        />
        <SettingsDivider />
        <Switch
          checked={draft.auto_download_updates}
          onChange={(event) =>
            patch({ auto_download_updates: event.currentTarget.checked })
          }
          label={t("updates.autoDownload")}
          description={t("updates.autoDownloadHint")}
        />
      </GroupCard>

      <GroupCard
        title={t("settings.updates.releaseTitle")}
        hint={t("settings.updates.releaseHint")}
      >
        <Group>
          <Button
            size="xs"
            variant="light"
            onClick={() => void openReleases()}
          >
            {t("settings.updates.openReleases")}
          </Button>
        </Group>
      </GroupCard>
    </>
  );
}
