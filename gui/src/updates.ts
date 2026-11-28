import { create } from "zustand";
import { getVersion } from "@tauri-apps/api/app";
import { isTauri } from "@tauri-apps/api/core";
import { relaunch } from "@tauri-apps/plugin-process";
import {
  check,
  type DownloadEvent,
  type Update,
} from "@tauri-apps/plugin-updater";
import { api } from "./api";
import i18n, { DEFAULT_LANGUAGE } from "./i18n";
import { isMockRequested } from "./mock";
import { useStore } from "./store";

/**
 * Update state for the official Tauri updater plugin.
 *
 * Kept out of `store.ts` because it owns a Rust `Update` resource, a
 * download progress stream and React-StrictMode-safe de-duplication.
 * The resource lives in a module variable, never in React state:
 * `check()` returns a resource that must be closed when discarded.
 */

export type UpdatePhase =
  | "idle"
  | "checking"
  | "up-to-date"
  | "available"
  | "downloading"
  | "downloaded"
  | "installing"
  | "error";

export type UpdateTrigger = "startup" | "settings" | "manual";

export interface UpdateInfo {
  version: string;
  currentVersion: string;
  date: string | null;
  body: string | null;
  /** Per-locale release notes from the manifest's `notes_i18n` field. */
  bodyI18n: Record<string, string> | null;
}

export interface UpdateProgress {
  downloaded: number;
  total: number | null;
}

interface UpdatesState {
  initialized: boolean;
  phase: UpdatePhase;
  currentVersion: string | null;
  info: UpdateInfo | null;
  progress: UpdateProgress | null;
  error: string | null;
  lastCheckedAt: number | null;
  lastTrigger: UpdateTrigger | null;
  /** Persisted in localStorage; automatic checks stay quiet for it. */
  skippedVersion: string | null;
  /** Session-only "later" dismissal; the status bar still advertises it. */
  dismissedVersion: string | null;
  dialogOpen: boolean;

  init: () => Promise<void>;
  /** Startup/settings checks honor the setting, offline and dev guards. */
  autoCheck: (trigger: "startup" | "settings") => Promise<void>;
  /** Always runs (except while downloading/installing). */
  checkNow: () => Promise<void>;
  startDownload: () => Promise<void>;
  install: () => Promise<void>;
  later: () => void;
  skipVersion: () => Promise<void>;
  openDialog: () => void;
  closeDialog: () => void;
  /** Test helper: close resources and reset the store. */
  reset: () => Promise<void>;
}

const SKIPPED_KEY = "httpc.skippedUpdateVersion";
const AUTO_CHECK_THROTTLE_MS = 5 * 60_000;
const CHECK_TIMEOUT_MS = 15_000;
const DOWNLOAD_TIMEOUT_MS = 10 * 60_000;

let activeUpdate: Update | null = null;
let checkInFlight: Promise<void> | null = null;
let downloadInFlight = false;
let sessionSeq = 0;
let lastAutoCheckAt = 0;

function readSkipped(): string | null {
  try {
    return globalThis.localStorage?.getItem(SKIPPED_KEY) ?? null;
  } catch {
    return null;
  }
}

function writeSkipped(version: string | null): void {
  try {
    if (version) globalThis.localStorage?.setItem(SKIPPED_KEY, version);
    else globalThis.localStorage?.removeItem(SKIPPED_KEY);
  } catch {
    /* localStorage unavailable: skipping is best-effort */
  }
}

function inMockMode(): boolean {
  try {
    return isMockRequested();
  } catch {
    return false;
  }
}

async function closeUpdate(update: Update | null): Promise<void> {
  if (!update) return;
  try {
    await update.close();
  } catch {
    /* resource already gone */
  }
}

async function closeActive(): Promise<void> {
  const update = activeUpdate;
  activeUpdate = null;
  await closeUpdate(update);
}

function canAutoCheck(): boolean {
  if (!isTauri() || inMockMode() || import.meta.env.DEV) return false;
  const { settings, offline } = useStore.getState();
  if (!settings || !settings.auto_check_updates || offline) return false;
  if (typeof navigator !== "undefined" && navigator.onLine === false) {
    return false;
  }
  return true;
}

function busyPhase(phase: UpdatePhase): boolean {
  return (
    phase === "downloading" || phase === "downloaded" || phase === "installing"
  );
}

function applyProgress(event: DownloadEvent): void {
  if (event.event === "Started") {
    useUpdates.setState({
      progress: { downloaded: 0, total: event.data.contentLength ?? null },
    });
  } else if (event.event === "Progress") {
    useUpdates.setState((state) => ({
      progress: {
        downloaded: (state.progress?.downloaded ?? 0) + event.data.chunkLength,
        total: state.progress?.total ?? null,
      },
    }));
  }
}

/** Keep only string, non-empty entries of the manifest's `notes_i18n`. */
function readNotesByLanguage(
  rawJson: Record<string, unknown> | undefined,
): Record<string, string> | null {
  const value = rawJson?.notes_i18n;
  if (!value || typeof value !== "object" || Array.isArray(value)) return null;
  const notes: Record<string, string> = {};
  for (const [locale, text] of Object.entries(value)) {
    if (typeof text === "string" && text.trim()) notes[locale] = text;
  }
  return Object.keys(notes).length > 0 ? notes : null;
}

/**
 * Pick the notes for the active UI language. Missing translations fall
 * back to English, then to the plain `notes` field of the manifest.
 */
export function resolveUpdateNotes(
  info: UpdateInfo,
  language: string,
): string | null {
  if (!info.bodyI18n) return info.body;
  return info.bodyI18n[language] ?? info.bodyI18n[DEFAULT_LANGUAGE] ?? info.body;
}

export const useUpdates = create<UpdatesState>((set, get) => {
  async function runCheck(trigger: UpdateTrigger): Promise<void> {
    if (checkInFlight) return checkInFlight;
    if (busyPhase(get().phase)) return;

    if (!isTauri() || inMockMode()) {
      set({
        phase: "error",
        error: i18n.t("updates.desktopOnly"),
        lastCheckedAt: Date.now(),
        lastTrigger: trigger,
      });
      return;
    }

    const seqAtStart = ++sessionSeq;
    set({ phase: "checking", error: null, lastTrigger: trigger });

    checkInFlight = (async () => {
      try {
        const settings = useStore.getState().settings;
        let proxy: string | undefined;
        if (settings?.proxy.mode === "manual") {
          try {
            proxy = (await api.effectiveProxy()) ?? undefined;
          } catch {
            proxy = undefined;
          }
        }
        const next = await check({
          timeout: CHECK_TIMEOUT_MS,
          ...(proxy ? { proxy } : {}),
        });

        // A skip/close happened while the request was in flight.
        if (seqAtStart !== sessionSeq) {
          await closeUpdate(next);
          return;
        }

        await closeActive();
        activeUpdate = next;
        const now = Date.now();

        if (!next) {
          set({
            phase: "up-to-date",
            info: null,
            progress: null,
            error: null,
            lastCheckedAt: now,
          });
          return;
        }

        const skipped =
          trigger !== "manual" && next.version === get().skippedVersion;
        if (skipped) {
          await closeActive();
          set({
            phase: "idle",
            info: null,
            progress: null,
            error: null,
            lastCheckedAt: now,
          });
          return;
        }

        set({
          phase: "available",
          info: {
            version: next.version,
            currentVersion: next.currentVersion,
            date: next.date ?? null,
            body: next.body ?? null,
            bodyI18n: readNotesByLanguage(next.rawJson),
          },
          progress: null,
          error: null,
          lastCheckedAt: now,
        });

        if (useStore.getState().settings?.auto_download_updates) {
          void get().startDownload();
        }
      } catch (error) {
        if (seqAtStart !== sessionSeq) return;
        set({
          // Keep an already-known update usable when a re-check fails.
          phase: activeUpdate ? "available" : "error",
          error: String(error),
          lastCheckedAt: Date.now(),
        });
      } finally {
        checkInFlight = null;
      }
    })();

    return checkInFlight;
  }

  return {
    initialized: false,
    phase: "idle",
    currentVersion: null,
    info: null,
    progress: null,
    error: null,
    lastCheckedAt: null,
    lastTrigger: null,
    skippedVersion: null,
    dismissedVersion: null,
    dialogOpen: false,

    async init() {
      if (get().initialized) return;
      set({ initialized: true, skippedVersion: readSkipped() });
      if (!isTauri()) return;
      try {
        set({ currentVersion: await getVersion() });
      } catch {
        /* version unavailable: the UI shows a dash */
      }
    },

    async autoCheck(trigger) {
      if (!canAutoCheck()) return;
      if (busyPhase(get().phase)) return;

      const now = Date.now();
      if (now - lastAutoCheckAt < AUTO_CHECK_THROTTLE_MS) {
        return;
      }
      lastAutoCheckAt = now;
      await runCheck(trigger);
    },

    async checkNow() {
      await runCheck("manual");
    },

    async startDownload() {
      const update = activeUpdate;
      if (!update || get().phase !== "available" || downloadInFlight) return;
      downloadInFlight = true;
      set({ phase: "downloading", progress: { downloaded: 0, total: null }, error: null });
      try {
        await update.download(applyProgress, { timeout: DOWNLOAD_TIMEOUT_MS });
        set((state) => ({
          phase: "downloaded",
          progress: state.progress
            ? {
                ...state.progress,
                downloaded: state.progress.total ?? state.progress.downloaded,
              }
            : null,
          error: null,
        }));
      } catch (error) {
        set({ phase: "available", error: String(error) });
      } finally {
        downloadInFlight = false;
      }
    },

    async install() {
      const update = activeUpdate;
      if (!update || get().phase !== "downloaded") return;
      if (import.meta.env.DEV) {
        set({ error: i18n.t("updates.devInstallBlocked") });
        return;
      }
      set({ phase: "installing", error: null });
      try {
        // Windows install exits the process: never lose unsaved buffers.
        const saved = await useStore.getState().saveAllDirty();
        if (!saved) {
          set({
            phase: "downloaded",
            error: i18n.t("updates.saveFailed"),
          });
          return;
        }
        await update.install();
        // Windows exits inside install(); macOS/Linux need the relaunch.
        await relaunch();
      } catch (error) {
        set({ phase: "downloaded", error: String(error) });
      }
    },

    later() {
      set({
        dialogOpen: false,
        dismissedVersion: get().info?.version ?? null,
      });
    },

    async skipVersion() {
      const version = get().info?.version;
      const phase = get().phase;
      if (!version || (phase !== "available" && phase !== "downloaded")) return;
      writeSkipped(version);
      // Invalidate any in-flight check and release the Rust resource.
      ++sessionSeq;
      await closeActive();
      set({
        phase: "idle",
        info: null,
        progress: null,
        error: null,
        skippedVersion: version,
        dialogOpen: false,
      });
    },

    openDialog() {
      set({ dialogOpen: true });
    },

    closeDialog() {
      get().later();
    },

    async reset() {
      ++sessionSeq;
      await closeActive();
      checkInFlight = null;
      downloadInFlight = false;
      lastAutoCheckAt = 0;
      set({
        initialized: false,
        phase: "idle",
        currentVersion: null,
        info: null,
        progress: null,
        error: null,
        lastCheckedAt: null,
        lastTrigger: null,
        skippedVersion: null,
        dismissedVersion: null,
        dialogOpen: false,
      });
    },
  };
});
