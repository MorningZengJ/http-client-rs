import { SegmentedControl, TextInput } from "@mantine/core";
import { IconPlugConnected } from "@tabler/icons-react";
import { useTranslation } from "react-i18next";
import type { ProxyMode } from "../../../types";
import {
  SettingsNumberInput,
  SettingsRow,
  SettingsSection,
  SettingsSelect,
  SettingsTextInput,
} from "../primitives";
import { ProbeInstrument } from "../widgets";
import type { SectionProps } from "./sectionProps";

export function ProxySettings({
  draft,
  patchProxy,
  probe,
  setProbe,
  runProbe,
}: SectionProps) {
  const { t } = useTranslation();
  const manual = draft.proxy.manual;
  const patchManual = (next: Partial<typeof manual>) =>
    patchProxy({ manual: { ...manual, ...next } });

  return (
    <>
      <SettingsSection
        title={t("settings.proxy.mode.title")}
        hint={t("settings.proxy.mode.hint")}
      >
        <div className="settings-control-block">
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
        </div>
      </SettingsSection>

      {draft.proxy.mode === "manual" && (
        <SettingsSection title={t("settings.proxy.manual.title")}>
          <SettingsRow label={t("settings.proxy.manual.protocol")}>
            <SettingsSelect
              label={t("settings.proxy.manual.protocol")}
              width={140}
              value={manual.protocol}
              data={[
                { label: "HTTP", value: "http" },
                { label: "SOCKS5", value: "socks5" },
              ]}
              onChange={(value) =>
                patchManual({
                  protocol: value === "socks5" ? "socks5" : "http",
                })
              }
            />
          </SettingsRow>
          <SettingsRow label={t("settings.proxy.manual.host")}>
            <SettingsTextInput
              label={t("settings.proxy.manual.host")}
              value={manual.host}
              width={220}
              onChange={(value) => patchManual({ host: value })}
            />
          </SettingsRow>
          <SettingsRow label={t("settings.proxy.manual.port")}>
            <SettingsNumberInput
              label={t("settings.proxy.manual.port")}
              value={manual.port}
              min={1}
              max={65535}
              width={110}
              onChange={(value) => patchManual({ port: value })}
            />
          </SettingsRow>
          <SettingsRow label={t("settings.proxy.manual.username")}>
            <SettingsTextInput
              label={t("settings.proxy.manual.username")}
              value={manual.username ?? ""}
              width={220}
              onChange={(value) => patchManual({ username: value || null })}
            />
          </SettingsRow>
          <SettingsRow label={t("settings.proxy.manual.password")}>
            <SettingsTextInput
              label={t("settings.proxy.manual.password")}
              type="password"
              value={manual.password ?? ""}
              width={220}
              onChange={(value) => patchManual({ password: value || null })}
            />
          </SettingsRow>
        </SettingsSection>
      )}

      <SettingsSection
        title={t("settings.proxy.test.title")}
        hint={t("settings.proxy.test.hint")}
      >
        <ProbeInstrument probe={probe} mode={draft.proxy.mode} />
        <div className="probe-row">
          <TextInput
            placeholder="https://example.com"
            aria-label={t("settings.proxy.test.addressAria")}
            value={probe.url}
            classNames={{ input: "st-input" }}
            style={{ flex: 1 }}
            onChange={(event) => {
              // Capture eagerly: React nulls currentTarget once the
              // handler returns, and the updater runs later.
              const url = event.currentTarget.value;
              setProbe((current) => ({
                ...current,
                url,
                result: null,
                error: null,
              }));
              // Keep the draft in lockstep: Save persists
              // draft.proxy.last_test_url, so an edit that never ran
              // through the test button would otherwise be dropped.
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
      </SettingsSection>
    </>
  );
}
