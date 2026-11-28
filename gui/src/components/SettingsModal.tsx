import { useEffect, useRef, useState } from "react";
import { Button, Group, Modal, Text } from "@mantine/core";
import { IconCheck } from "@tabler/icons-react";
import { useTranslation } from "react-i18next";
import { api } from "../api";
import {
  applyLanguage,
  getCachedSystemLocale,
  rememberSystemLocale,
} from "../i18n";
import { useStore } from "../store";
import { useUpdates } from "../updates";
import type {
  AppSettings,
  ProxySettings,
  ResponseOutputSettings,
} from "../types";
import { categoryMeta } from "./settings/catalog";
import { PanelHead } from "./settings/primitives";
import { SettingsSidebar } from "./settings/Sidebar";
import {
  AppearanceSection,
  EditorSection,
  GeneralSection,
  ProxySection,
  SecuritySection,
  ShortcutsSection,
  UpdatesSection,
  WorkspaceSection,
  type SectionProps,
} from "./settings/sections";
import type { ProbeState } from "./settings/widgets";

/**
 * Settings dialog (Premium Dark): title bar → channel sidebar + panel
 * (mono eyebrow → title → purpose → group cards) → fixed footer.
 * Edits stay in a draft until 保存 — 「测试连接」 runs against the
 * draft (test before commit) and the test URL persists immediately;
 * skins commit on click (see `commitSkin`). Structure lives in
 * `./settings/*`; this file owns state and composition only.
 */
export function SettingsModal() {
  const { t } = useTranslation();
  const opened = useStore((s) => s.settingsOpen);
  const close = useStore((s) => s.closeSettings);
  const saved = useStore((s) => s.settings);

  const [category, setCategory] = useState("general");
  const [draft, setDraft] = useState<AppSettings | null>(null);
  const [ignoredText, setIgnoredText] = useState("");
  const [probe, setProbe] = useState<ProbeState>({
    url: "",
    loading: false,
    result: null,
    error: null,
  });
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [savedFlash, setSavedFlash] = useState(false);

  // Every open re-fetches settings straight from the backend: the file
  // is the source of truth (probes persist the test URL through it, and
  // it may change on disk between opens). The draft is created from
  // that fresh snapshot and dropped again on close; a sequence token
  // discards superseded fetches (close, reopen) so a slow response can
  // never clobber an in-progress draft.
  const openSeq = useRef(0);
  useEffect(() => {
    if (!opened) {
      setDraft(null);
      openSeq.current += 1;
      return;
    }
    const seq = ++openSeq.current;
    void (async () => {
      let fresh: AppSettings | null = null;
      try {
        fresh = await api.getSettings();
        useStore.getState().setSettings(fresh);
      } catch {
        // Fall back to whatever the store has (may still be null).
        fresh = useStore.getState().settings;
      }
      if (!fresh || seq !== openSeq.current) return;
      setDraft(structuredClone(fresh));
      setIgnoredText(fresh.ignored_dirs.join("\n"));
      setProbe({
        url: fresh.proxy.last_test_url ?? "",
        loading: false,
        result: null,
        error: null,
      });
      setSaveError(null);
      setSavedFlash(false);
      // Entry point picks the page (status bar Proxy → 代理, gear → 通用);
      // later sidebar clicks live in `category` until the next open.
      setCategory(useStore.getState().settingsCategory);
      // Opening Settings is a user-visible moment: refresh the update
      // state (the update store throttles to once per 5 minutes and
      // honors the automatic-check switch).
      void useUpdates.getState().autoCheck("settings");
    })();
  }, [opened]);

  const patch = (next: Partial<AppSettings>) =>
    setDraft((current) => (current ? { ...current, ...next } : current));
  const patchProxy = (next: Partial<ProxySettings>) =>
    setDraft((current) =>
      current ? { ...current, proxy: { ...current.proxy, ...next } } : current,
    );
  const patchResponseOutput = (next: Partial<ResponseOutputSettings>) =>
    setDraft((current) =>
      current
        ? {
            ...current,
            response_output: { ...current.response_output, ...next },
          }
        : current,
    );

  const save = async () => {
    if (!draft) return;
    const next: AppSettings = {
      ...draft,
      ignored_dirs: ignoredText
        .split("\n")
        .map((line) => line.trim())
        .filter(Boolean),
      // Normalize structured output rows; a row without a directory is
      // unfinished, and an empty path means "inherit" (no rule at all).
      response_output: {
        ...draft.response_output,
        dir: draft.response_output.dir.trim(),
        rules: draft.response_output.rules
          .map((rule) => ({
            dir: rule.dir.trim(),
            path: rule.path.trim(),
          }))
          .filter((rule) => rule.dir !== "" && rule.path !== ""),
      },
    };
    const ignoreListChanged =
      saved !== null &&
      JSON.stringify(saved.ignored_dirs) !== JSON.stringify(next.ignored_dirs);
    setSaving(true);
    setSaveError(null);
    try {
      await api.saveSettings(next);
      useStore.getState().setSettings(next);
      const osLocale =
        next.language === "auto"
          ? (getCachedSystemLocale() ??
            (await api.systemLocale().catch(() => null)))
          : null;
      rememberSystemLocale(osLocale);
      applyLanguage(next.language, osLocale);
      if (ignoreListChanged) void useStore.getState().rescanWorkspace();
      // Light confirmation before the dialog retires.
      setSaving(false);
      setSavedFlash(true);
      await new Promise((resolve) => setTimeout(resolve, 650));
      setSavedFlash(false);
      close();
    } catch (error) {
      setSaveError(String(error));
      setSaving(false);
    }
  };

  const runProbe = async () => {
    if (!draft) return;
    const url = probe.url.trim();
    if (!url) {
      setProbe((current) => ({ ...current, error: t("settings.testUrlRequired") }));
      return;
    }
    setProbe((current) => ({ ...current, loading: true, error: null, result: null }));
    try {
      const result = await api.testConnection(url, draft);
      // The backend persisted the URL; mirror it into the saved store
      // (echo on next open) *and* the draft, so a later save cannot
      // overwrite it with a stale value.
      const savedNow = useStore.getState().settings;
      if (savedNow) {
        useStore.getState().setSettings({
          ...savedNow,
          proxy: { ...savedNow.proxy, last_test_url: url },
        });
      }
      patchProxy({ last_test_url: url });
      setProbe((current) => ({ ...current, loading: false, result }));
    } catch (error) {
      setProbe((current) => ({ ...current, loading: false, error: String(error) }));
    }
  };

  const renderPanel = () => {
    if (!draft) {
      return (
        <Text size="sm" c="dimmed">
          {t("settings.loading")}
        </Text>
      );
    }
    const meta = categoryMeta(category);
    const props: SectionProps = {
      draft,
      patch,
      patchProxy,
      patchResponseOutput,
      probe,
      setProbe,
      runProbe,
    };
    return (
      <>
        <PanelHead
          eyebrow={meta.eyebrow}
          title={t(meta.labelKey)}
          desc={t(meta.descKey)}
        />
        <div className="settings-groups">
          {category === "general" && <GeneralSection {...props} />}
          {category === "appearance" && <AppearanceSection {...props} />}
          {category === "editor" && <EditorSection {...props} />}
          {category === "proxy" && <ProxySection {...props} />}
          {category === "security" && <SecuritySection {...props} />}
          {category === "workspace" && (
            <WorkspaceSection
              {...props}
              ignoredText={ignoredText}
              setIgnoredText={setIgnoredText}
            />
          )}
          {category === "updates" && <UpdatesSection {...props} />}
          {category === "shortcuts" && <ShortcutsSection {...props} />}
        </div>
      </>
    );
  };

  return (
    <Modal
      opened={opened}
      onClose={close}
      title={t("settings.title")}
      // Mantine derives `size` as rem (51.25rem → 666px under this
      // app's 13px root) and pins it as BOTH flex-basis and max-width —
      // flex-basis beats `width`. All three are pinned here in px, and
      // the dialog bands (title / body / footer) lay out as a column.
      size="820px"
      centered
      closeOnClickOutside={false}
      closeButtonProps={{ className: "settings-close", "aria-label": t("settings.closeAria") }}
      styles={{
        content: {
          flexBasis: "min(820px, calc(100vw - 40px))",
          width: "min(820px, calc(100vw - 40px))",
          maxWidth: "820px",
          height: "min(596px, calc(100vh - 40px))",
          display: "flex",
          flexDirection: "column",
          padding: 0,
          overflow: "hidden",
          background: "var(--st-bg)",
          borderColor: "var(--st-border)",
          borderRadius: "var(--st-dlg-radius)",
          boxShadow: "0 24px 64px -16px rgb(0 0 0 / 60%)",
        },
        // Mantine wraps our nodes in `.mantine-Modal-body`; without
        // growing THIS layer the tall sections push the footer out of
        // the dialog (flex-grow: 0 by default). Its default padding
        // (0 13px 13px) also left a gap under the footer and inset the
        // bands — kill it so header/body/footer are full-bleed.
        body: {
          flex: "1 1 auto",
          minHeight: 0,
          display: "flex",
          flexDirection: "column",
          overflow: "hidden",
          padding: 0,
        },
        header: {
          padding: "0 10px 0 22px",
          height: 52,
          flex: "0 0 auto",
          background: "var(--st-bg)",
          borderBottom: "1px solid var(--st-border)",
          borderRadius: 0,
        },
        title: {
          fontFamily: "var(--font-ui)",
          fontSize: "15.5px",
          fontWeight: 600,
          color: "var(--st-text)",
          letterSpacing: "0.01em",
        },
        close: {
          color: "var(--st-text-3)",
          width: 32,
          height: 32,
          borderRadius: 8,
        },
      }}
    >
      <div className="settings-body">
        <SettingsSidebar active={category} onSelect={setCategory} />
        <div className="settings-panel">{renderPanel()}</div>
      </div>

      <Group justify="flex-end" gap={10} className="settings-footer">
        {saveError && (
          <Text size="sm" className="st-save-error" style={{ flex: 1 }}>
            {t("settings.saveFailed", { error: saveError })}
          </Text>
        )}
        <Button
          variant="default"
          className="st-btn-cancel"
          onClick={close}
          disabled={saving}
        >
          {t("common.cancel")}
        </Button>
        <Button
          className="st-btn-save"
          onClick={() => void save()}
          loading={saving}
          disabled={!draft || savedFlash}
        >
          {savedFlash ? (
            <>
              <IconCheck size={14} /> {t("settings.saved")}
            </>
          ) : (
            t("common.save")
          )}
        </Button>
      </Group>
    </Modal>
  );
}
