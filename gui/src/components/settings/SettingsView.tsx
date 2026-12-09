import { useEffect, useMemo, useRef, useState } from "react";
import { Button, Text } from "@mantine/core";
import { IconCheck } from "@tabler/icons-react";
import { useTranslation } from "react-i18next";
import { api } from "../../api";
import { applyLanguage, getCachedSystemLocale, rememberSystemLocale } from "../../i18n";
import { useStore } from "../../store";
import { applyHttpTheme } from "../../editor/httpThemeRuntime";
import { resolveEditorColors } from "../../editor/httpTheme";
import {
  keymapConflicts,
  keymapForStorage,
  legacyBindingsFromKeymap,
  resolveKeymap,
} from "../../keymap/keymap";
import { useUpdates } from "../../updates";
import type { AppSettings, ProxySettings, ResponseOutputSettings } from "../../types";
import { categoryMeta } from "./catalog";
import { SettingsSidebar } from "./Sidebar";
import { Hint } from "../Hint";
import { SettingsHeader, SettingsStatus } from "./primitives";
import { type ProbeState } from "./widgets";
import { AboutSettings } from "./pages/AboutSettings";
import { AppearanceSettings } from "./pages/AppearanceSettings";
import { EditorSettings } from "./pages/EditorSettings";
import { GeneralSettings } from "./pages/GeneralSettings";
import { ProxySettings as ProxySettingsPage } from "./pages/ProxySettings";
import { SecuritySettings } from "./pages/SecuritySettings";
import { ShortcutSettings } from "./pages/ShortcutSettings";
import { type SectionProps } from "./pages/sectionProps";
import { UpdateSettings } from "./pages/UpdateSettings";
import { WorkspaceSettings } from "./pages/WorkspaceSettings";

/**
 * Settings as a workspace surface: rail + scrolling page + footer.
 * The draft lives here for the lifetime of the Settings tab (it stays
 * mounted while a file tab is active underneath), and every edit is
 * kept in lockstep with the store's close guard. Opening Settings
 * re-fetches from the backend because the settings file is the source
 * of truth (probes persist the test URL through it, and it may have
 * changed on disk between opens).
 */
export function SettingsView() {
  const { t } = useTranslation();
  const saved = useStore((s) => s.settings);
  const category = useStore((s) => s.settingsCategory);
  const setCategory = useStore((s) => s.setSettingsCategory);
  const setDirty = useStore((s) => s.setSettingsDirty);
  const settingsActive = useStore((s) => s.settingsActive);
  const registerSettingsSave = useStore((s) => s.registerSettingsSave);

  const [draft, setDraft] = useState<AppSettings | null>(null);
  const [ignoredText, setIgnoredText] = useState("");
  const [ignoredDirty, setIgnoredDirty] = useState(false);
  const [probe, setProbe] = useState<ProbeState>({
    url: "",
    loading: false,
    result: null,
    error: null,
  });
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [savedFlash, setSavedFlash] = useState(false);
  const scrollRef = useRef<HTMLDivElement>(null);
  const saveRef = useRef<() => Promise<void>>(async () => {});

  // Shortcut conflicts block saving from any category, so compute them
  // from the whole draft rather than only while the Shortcuts page is
  // visible.
  const conflicts = useMemo(() => keymapConflicts(resolveKeymap(draft)), [draft]);

  useEffect(() => {
    let cancelled = false;
    void (async () => {
      let fresh: AppSettings | null = null;
      try {
        fresh = await api.getSettings();
        if (!cancelled) useStore.getState().setSettings(fresh);
      } catch {
        // Fall back to whatever the store has (may still be null).
        fresh = useStore.getState().settings;
      }
      if (cancelled || !fresh) return;
      setDraft(structuredClone(fresh));
      setIgnoredText(fresh.ignored_dirs.join("\n"));
      setIgnoredDirty(false);
      setProbe({
        url: fresh.proxy.last_test_url ?? "",
        loading: false,
        result: null,
        error: null,
      });
      setSaveError(null);
      setSavedFlash(false);
      // Opening Settings is a user-visible moment: refresh the update
      // state (the update store throttles to once per 5 minutes and
      // honors the automatic-check switch).
      void useUpdates.getState().autoCheck("settings");
    })();
    return () => {
      cancelled = true;
    };
  }, []);

  // Derive the dirty flag: the draft differs from the persisted
  // snapshot, or the ignored-directories text was edited directly.
  // A committed skin does not make the page dirty: the draft and the
  // saved snapshot agree on it. Serialization is memoized so unrelated
  // keystrokes do not stringify the whole settings tree twice.
  const draftJson = useMemo(() => (draft === null ? "" : JSON.stringify(draft)), [draft]);
  const savedJson = useMemo(() => (saved === null ? "" : JSON.stringify(saved)), [saved]);
  const dirty = ignoredDirty || (draft !== null && saved !== null && draftJson !== savedJson);

  // The tab's close button consults the store guard, so mirror the
  // draft's dirty state there.
  useEffect(() => {
    setDirty(dirty);
    return () => setDirty(false);
  }, [dirty, setDirty]);

  // Each category starts at the top of the scrolling page.
  useEffect(() => {
    scrollRef.current?.scrollTo({ top: 0 });
  }, [category]);

  // Bring focus to the settings surface when it takes over, so keyboard
  // users continue from there (the rail is Tab-reachable from it).
  useEffect(() => {
    if (settingsActive) scrollRef.current?.focus();
  }, [settingsActive]);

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
  const setIgnoredTextField = (value: string) => {
    setIgnoredText(value);
    setIgnoredDirty(true);
  };

  const save = async () => {
    if (!draft) return;
    // Defense in depth: the footer and the global Ctrl+S both route
    // here, and a hand-edited file may carry a conflict the UI only
    // discovered after the fact. The footer already shows the reason.
    if (conflicts.length > 0) return;
    const resolvedKeymap = resolveKeymap(draft);
    const next: AppSettings = {
      ...draft,
      // Persist the full resolved keymap; the four legacy fields are
      // mirrored for older builds and are shadowed by the map.
      keybindings: keymapForStorage(resolvedKeymap),
      ...legacyBindingsFromKeymap(resolvedKeymap),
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
      // Invalid hand-typed colors heal to the built-in palette on save.
      editor_colors: resolveEditorColors(draft.editor_colors),
    };
    const ignoreListChanged =
      saved !== null && JSON.stringify(saved.ignored_dirs) !== JSON.stringify(next.ignored_dirs);
    setSaving(true);
    setSaveError(null);
    try {
      await api.saveSettings(next);
      useStore.getState().setSettings(next);
      applyHttpTheme(next.editor_colors);
      const osLocale =
        next.language === "auto"
          ? (getCachedSystemLocale() ?? (await api.systemLocale().catch(() => null)))
          : null;
      rememberSystemLocale(osLocale);
      applyLanguage(next.language, osLocale);
      if (ignoreListChanged) void useStore.getState().rescanWorkspace();
      // The draft now equals what is on disk; a light confirmation
      // replaces the action button briefly.
      setDraft(next);
      setIgnoredText(next.ignored_dirs.join("\n"));
      setIgnoredDirty(false);
      setSaving(false);
      setSavedFlash(true);
      await new Promise((resolve) => setTimeout(resolve, 650));
      setSavedFlash(false);
    } catch (error) {
      setSaveError(String(error));
      setSaving(false);
    }
  };

  // Global Ctrl+S in Settings must run the same closure (dirty check,
  // conflict gate, normalization). Keep the latest closure in a ref so
  // the store registration stays stable.
  useEffect(() => {
    saveRef.current = save;
  });
  useEffect(() => {
    registerSettingsSave(() => saveRef.current());
    return () => registerSettingsSave(null);
  }, [registerSettingsSave]);

  const revert = () => {
    if (!saved) return;
    setDraft(structuredClone(saved));
    setIgnoredText(saved.ignored_dirs.join("\n"));
    setIgnoredDirty(false);
    setProbe({
      url: saved.proxy.last_test_url ?? "",
      loading: false,
      result: null,
      error: null,
    });
    setSaveError(null);
    setSavedFlash(false);
    setDirty(false);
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

  const active = categoryMeta(category).id;
  const meta = categoryMeta(category);
  const sectionProps: SectionProps = {
    draft: draft!,
    patch,
    patchProxy,
    patchResponseOutput,
    probe,
    setProbe,
    runProbe,
  };

  const renderPage = () => {
    switch (active) {
      case "general":
        return <GeneralSettings {...sectionProps} />;
      case "appearance":
        return <AppearanceSettings {...sectionProps} />;
      case "editor":
        return <EditorSettings {...sectionProps} />;
      case "proxy":
        return <ProxySettingsPage {...sectionProps} />;
      case "security":
        return <SecuritySettings {...sectionProps} />;
      case "workspace":
        return (
          <WorkspaceSettings
            {...sectionProps}
            ignoredText={ignoredText}
            setIgnoredText={setIgnoredTextField}
          />
        );
      case "shortcuts":
        return <ShortcutSettings {...sectionProps} />;
      case "updates":
        return <UpdateSettings {...sectionProps} />;
      case "about":
        return <AboutSettings />;
      default:
        return null;
    }
  };

  return (
    <div className="settings-view">
      <SettingsSidebar active={active} onSelect={setCategory} />

      <div className="settings-main">
        <div className="settings-scroll" ref={scrollRef} tabIndex={-1}>
          <div className="settings-page">
            {draft ? (
              <>
                <SettingsHeader
                  eyebrow={meta.eyebrow}
                  title={t(meta.labelKey)}
                  desc={t(meta.descKey)}
                />
                {renderPage()}
              </>
            ) : (
              <Text size="sm" c="dimmed" className="settings-loading">
                {t("settings.loading")}
              </Text>
            )}
          </div>
        </div>

        <footer className="settings-footer">
          {saveError ? (
            <SettingsStatus tone="error">
              {t("settings.saveFailed", { error: saveError })}
            </SettingsStatus>
          ) : null}
          {conflicts.length > 0 ? (
            <SettingsStatus tone="error">{t("settings.shortcuts.conflictSummary")}</SettingsStatus>
          ) : null}
          {savedFlash ? (
            <SettingsStatus tone="success">{t("settings.saved")}</SettingsStatus>
          ) : null}
          {dirty && !saving && !saveError ? (
            <Text size="xs" className="settings-unsaved">
              {t("settings.page.unsaved")}
            </Text>
          ) : null}
          <span className="settings-footer-spacer" />
          <Hint label={t("settings.page.revertHint")}>
            <Button
              variant="default"
              className="st-btn-cancel"
              disabled={!dirty || saving || savedFlash}
              onClick={revert}
            >
              {t("settings.page.revert")}
            </Button>
          </Hint>
          <Hint label={t("settings.page.saveHint")}>
            <Button
              className="st-btn-save"
              onClick={() => void save()}
              loading={saving}
              disabled={!draft || savedFlash || conflicts.length > 0}
            >
              {savedFlash ? (
                <>
                  <IconCheck size={14} /> {t("settings.saved")}
                </>
              ) : (
                t("common.save")
              )}
            </Button>
          </Hint>
        </footer>
      </div>
    </div>
  );
}
