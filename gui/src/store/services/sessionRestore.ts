import { api } from "../../api";
import { applyThemeSafely } from "../../editor/themeBridge";
import { decodeHistoryFile } from "../../historyFile";
import i18n, { applyLanguage, rememberSystemLocale } from "../../i18n";
import { notify } from "../../notifications";
import { applySkin } from "../../skins";
import type { AppState } from "../types";
import { LS_ACTIVE, LS_LAST_FILE, LS_ROOTS, LS_TABS } from "../storageKeys";

export interface SessionRestoreDeps {
  set: (patch: Partial<AppState>) => void;
  get: () => AppState;
  applyRoots: (roots: string[]) => void;
  rescan: (options?: { silent?: boolean }) => Promise<void>;
  persistTabs: () => void;
}

/** Restore settings, history, workspace roots and open tabs at startup. */
export async function restoreSession({
  set,
  get,
  applyRoots,
  rescan,
  persistTabs,
}: SessionRestoreDeps): Promise<void> {
  // Settings first: the initial scan and every editor effect read
  // them (backend falls back to defaults if this call fails).
  try {
    const settings = await api.getSettings();
    set({ settings });
    // Apply persisted editor colors before any editor mounts (queued
    // by the theme bridge until the lazy editor chunk loads).
    applyThemeSafely(settings.editor_colors);
    // settings.toml is the source of truth over localStorage.
    applySkin(settings.skin);
    const osLocale =
      settings.language === "auto" ? await api.systemLocale().catch(() => null) : null;
    rememberSystemLocale(osLocale);
    applyLanguage(settings.language, osLocale);
  } catch {
    // Leave null; UI fallbacks mirror the backend defaults.
  }
  // History is independent of tabs; load before them so no run can
  // race this read (execute() needs a tab, and tabs open below).
  // Failure → empty history; never blocks the rest of the restore.
  // Read-only: saves happen only on mutations (execute/delete).
  try {
    const entries = decodeHistoryFile(await api.loadHistory());
    set({ history: entries, selectedHistoryId: entries[0]?.id ?? null });
  } catch (error) {
    set({ history: [], selectedHistoryId: null });
    notify({
      level: "error",
      title: i18n.t("history.loadFailedTitle"),
      detail: String(error),
      source: i18n.t("source.history"),
    });
  }
  try {
    // Roots are backend-owned (settings.toml). Older builds kept
    // them in localStorage; adopt that list exactly once.
    let roots = get().settings?.workspace_roots ?? [];
    if (roots.length === 0) {
      const rawRoots = localStorage.getItem(LS_ROOTS);
      if (rawRoots) {
        const parsed: unknown = JSON.parse(rawRoots);
        if (Array.isArray(parsed)) {
          const legacy = parsed.filter((r): r is string => typeof r === "string");
          if (legacy.length > 0) {
            roots = await api.migrateWorkspaceRoots(legacy);
          }
        }
        // Adopted (or all stale): the legacy list must not be read
        // again after the user removes every root later.
        localStorage.removeItem(LS_ROOTS);
      }
    } else {
      localStorage.removeItem(LS_ROOTS);
    }
    applyRoots(roots);
    if (roots.length > 0) await rescan();

    let paths: string[] = [];
    const rawTabs = localStorage.getItem(LS_TABS);
    if (rawTabs) {
      const parsed: unknown = JSON.parse(rawTabs);
      if (Array.isArray(parsed)) {
        paths = parsed.filter((p): p is string => typeof p === "string");
      }
    } else {
      const lastFile = localStorage.getItem(LS_LAST_FILE);
      if (lastFile) paths = [lastFile];
    }

    for (const path of paths) {
      await get().openPath(path);
    }

    // Prefer the remembered active tab, else the last one opened.
    const remembered = localStorage.getItem(LS_ACTIVE);
    const target = remembered && paths.includes(remembered) ? remembered : paths[paths.length - 1];
    if (target) {
      const match = get().tabs.find((tab) => tab.path === target);
      if (match) {
        set({ activePath: match.path });
        persistTabs();
      }
    }
    // Restore is best-effort: a file deleted since last session is
    // simply not reopened (the failure is recorded as a notification).
  } catch {
    // Corrupt localStorage entries are not worth surfacing.
  }
}
