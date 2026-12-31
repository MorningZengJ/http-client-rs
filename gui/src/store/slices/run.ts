import type { StateCreator } from "zustand";

import { api } from "../../api";
import { consoleRunsFromResults, hasConsoleOutput } from "../../consolePayload";
import i18n from "../../i18n";
import { locateHistoryRequest, upsertHistory } from "../../history";
import { useLayout } from "../../layout";
import { notify } from "../../notifications";
import { basename, parentDir, samePath } from "../../path";
import { collectResponseRefs, insertResponseRefs } from "../../responseRefs";
import { guardRun } from "../../runGuard";
import { isSavedResult, type SaveResult } from "../../saveDecision";
import { describeRunError } from "../../scriptDebug";
import type { AppState, OpenTab } from "../types";
import type { RequestSummary } from "../../types";
import { activeTab } from "../selectors";
import { runtime } from "../runtime";
import { persistHistory } from "./history";

export interface RunSlice {
  /** A request batch or standalone script run is in flight. */
  running: boolean;
  runSelected: () => Promise<void>;
  runAll: (iterate?: string) => Promise<void>;
  /** Run the active interceptor tab's script standalone. */
  runScript: () => Promise<void>;
  /** Re-run a history entry from its source file. */
  rerunHistory: (id: string) => Promise<void>;
}

/** Tab helpers shared with the actions that stay in the composition root. */
export interface RunDeps {
  tabByPath: (path: string) => OpenTab | undefined;
  patchTab: (path: string, patch: Partial<OpenTab>) => void;
  saveTab: (path: string) => Promise<SaveResult>;
  scheduleIdleSave: (path: string) => void;
  scheduleRefresh: (path: string | null) => void;
}

type RunInitializer = StateCreator<AppState, [], [], RunSlice>;
type RunSet = Parameters<RunInitializer>[0];
type RunGet = Parameters<RunInitializer>[1];

/**
 * Every executed request brings the Exchange window back: reveal it if
 * hidden and expand a collapsed Response section so the result lands in
 * view. Runs after the run guards and the pre-run save, right before the
 * backend call — a rejected guard or cancelled save never reveals it.
 */
function revealExchange(): void {
  const layout = useLayout.getState();
  if (!layout.visible.response) layout.toggleTool("response");
  if (useLayout.getState().respCollapsed) useLayout.getState().toggleSection("response");
}

/** Request execution, history rerun, and standalone interceptor runs. */
export function createRunSlice(set: RunSet, get: RunGet, deps: RunDeps): RunSlice {
  async function execute(options: {
    name?: string | null;
    index?: number | null;
    all: boolean;
    /**
     * Run outside the active tab (history rerun): supplies the source
     * path/content/environment directly. Without it the run uses the
     * active http tab exactly as before.
     */
    target?: { path: string; content: string; environment: string | null };
    /** JSON-array variable to iterate over (run-all only). */
    iterate?: string;
  }): Promise<void> {
    const { running, offline } = get();
    const target = options.target;
    const tab = activeTab(get());
    const guard = guardRun({
      running,
      offline,
      hasTarget: Boolean(target),
      tabIsHttp: tab?.kind === "http",
    });
    if (guard === "running") return;
    // Simulated offline (status bar): fail fast before any backend I/O.
    if (guard === "offline") {
      notify({
        level: "error",
        title: i18n.t("store.offlineTitle"),
        detail: i18n.t("store.offlineDetail"),
        source: i18n.t("source.run"),
      });
      return;
    }
    if (guard === "no-target") return;
    const path = target ? target.path : tab!.path;
    let content = target ? target.content : tab!.content;
    const environment = target ? target.environment : tab!.activeEnv;
    set({ running: true });
    try {
      // IDEA saves before running. The run itself uses the buffer, but a
      // conflict here must be resolved before we send stale content.
      if (!target) {
        const beforeSave = deps.tabByPath(path);
        if (beforeSave?.dirty) {
          const saved = await deps.saveTab(path);
          if (!isSavedResult(saved)) return;
        }
        const afterSave = deps.tabByPath(path);
        if (!afterSave) return;
        content = afterSave.content;
      }
      revealExchange();
      const outcome = await api.run({
        path,
        content,
        name: options.name ?? null,
        index: options.index ?? null,
        all: options.all,
        environment,
        roots: [...get().workspaceRoots],
        iterate: options.iterate ?? null,
      });
      const { results, error, pending_logs, pending_traces } = outcome;
      if (error) {
        // Structured failure: notify from the DTO (no string parsing)
        // and keep the failed phase's buffered console output visible
        // in the script console instead of losing it with the error.
        notify({
          level: "error",
          title:
            error.kind === "interceptor"
              ? i18n.t("store.interceptorErrorTitle")
              : i18n.t("store.requestFailedTitle"),
          detail: describeRunError(error),
          source: i18n.t("source.run"),
        });
        get().openScriptConsole({
          title: basename(path),
          ranAt: Date.now(),
          logs: pending_logs,
          traces: pending_traces,
          error,
          durationMs: null,
        });
        // `run_all` may have completed requests before the failure —
        // surface them on the tab like a successful batch would.
        if (results.length > 0 && deps.tabByPath(path)) {
          deps.patchTab(path, { results });
        }
        return;
      }
      // Results belong to the tab that initiated the run, even when the
      // user switched tabs while the request was in flight.
      if (deps.tabByPath(path)) deps.patchTab(path, { results });
      // Script output goes to the console tool window (never auto-
      // opened; a hidden window shows the stripe dot instead). Runs
      // with no console lines/traces leave the previous payload alone.
      const runs = consoleRunsFromResults(results);
      if (hasConsoleOutput(runs)) {
        get().setScriptConsole({
          title: basename(path),
          ranAt: Date.now(),
          logs: [],
          traces: [],
          error: null,
          durationMs: null,
          runs,
        });
      }
      // Record auto-saved bodies as `<>` references under their request
      // blocks. The buffer is authoritative, so the edit goes through
      // patchTab + the optional idle save — never straight to disk.
      const refs = collectResponseRefs(results);
      if (refs.length > 0) {
        const current = deps.tabByPath(path);
        if (current && current.kind === "http" && current.content === content) {
          const { content: next, foldLines } = insertResponseRefs(current.content, refs);
          if (next !== current.content) {
            deps.patchTab(path, { content: next, dirty: true });
            deps.scheduleIdleSave(path);
            // Ask the editor to fold the touched `<>` groups once it
            // has applied `next` (Monaco's own auto-fold only runs
            // once per model, on open).
            if (foldLines.length > 0) {
              set({
                pendingFold: {
                  path,
                  lines: foldLines,
                  seq: ++runtime.foldSeq,
                  content: next,
                },
              });
            }
          }
        } else if (current) {
          // Edited while the run was in flight: line numbers no longer
          // match the buffer, so skip rather than insert at a wrong spot.
          notify({
            level: "info",
            title: i18n.t("store.skippedRefsTitle"),
            detail: i18n.t("store.skippedRefsDetail"),
            source: i18n.t("source.run"),
          });
        }
        // Tab closed mid-flight → silently skip.
      }
      // Output failures never fail the run; report one warning per batch
      // (the response itself is in the Exchange/History panels).
      const saveErrors = [
        ...new Set(
          results
            .map((result) => result.auto_save_error)
            .filter((error): error is string => Boolean(error)),
        ),
      ];
      if (saveErrors.length > 0) {
        const shown = saveErrors.slice(0, 3).join("\n");
        notify({
          level: "warning",
          title: i18n.t("store.autoSaveFailedTitle"),
          detail: saveErrors.length > 3 ? `${shown}\n… (+${saveErrors.length - 3})` : shown,
          source: i18n.t("source.run"),
        });
      }
      // New bodies may not have produced a new `<>` line (same-second
      // rerun); index them now so the click target is available before
      // the debounced refresh lands.
      if (results.some((result) => result.auto_saved) && get().activePath === path) {
        void get().refreshResponseRefIndex();
      }
      // Record into the global history (one row per request block: a
      // `###` name, else method+URL as sent) and point the
      // Request/Response panels at this batch.
      const { next, selectedId } = upsertHistory(get().history, path, basename(path), results);
      // An all-`@no-log` batch produces no row; keep the current selection
      // instead of clearing the Request/Response panels.
      set(selectedId ? { history: next, selectedHistoryId: selectedId } : { history: next });
      persistHistory(next);
      // `>>` files and session values may have changed; re-analyze.
      deps.scheduleRefresh(path);
    } catch (error) {
      // Backend/IPC failures (bad input, command panics). Script
      // errors travel structured inside the outcome instead.
      notify({
        level: "error",
        title: i18n.t("store.requestFailedTitle"),
        detail: String(error),
        source: i18n.t("source.run"),
      });
    } finally {
      set({ running: false });
    }
  }

  return {
    running: false,

    runSelected() {
      const tab = activeTab(get());
      if (!tab || tab.kind !== "http") return Promise.resolve();
      if (tab.selectedIndex == null) {
        return execute({ all: false });
      }
      const selected = tab.requests[tab.selectedIndex];
      return selected ? execute({ index: selected.index, all: false }) : execute({ all: false });
    },

    runAll(iterate?: string) {
      return execute({ all: true, iterate });
    },

    /** Run the active interceptor tab's script standalone: save the
     *  buffer, execute the on-disk file's hooks against the
     *  same-directory `.http` context when one is open (else a
     *  synthetic request), and land the payload in the script console. */
    async runScript() {
      const tab = activeTab(get());
      if (!tab || tab.kind !== "interceptor" || get().running) return;
      if (get().offline) {
        notify({
          level: "error",
          title: i18n.t("store.offlineTitle"),
          detail: i18n.t("store.offlineDetail"),
          source: i18n.t("source.run"),
        });
        return;
      }
      set({ running: true });
      try {
        // The preview loads the file from disk (module loader reads
        // paths) — save first so the buffer's edits are the ones run.
        if (tab.dirty) {
          const saved = await deps.saveTab(tab.path);
          if (!isSavedResult(saved)) return;
        }
        const fresh = deps.tabByPath(tab.path);
        if (!fresh) return;
        // Interceptors sit beside the `.http` files they serve — pair
        // with an open sibling tab (saved first: the backend reads
        // disk) so hooks see real variables and the selected request.
        const sibling = get().tabs.find(
          (t) => t.kind === "http" && samePath(parentDir(t.path), parentDir(fresh.path)),
        );
        if (sibling?.dirty) {
          const saved = await deps.saveTab(sibling.path);
          if (!isSavedResult(saved)) return;
        }
        const context = sibling ? deps.tabByPath(sibling.path) : undefined;
        const index = context?.selectedIndex ?? null;
        const report = await api.runScript({
          scriptPath: fresh.path,
          httpPath: context?.path ?? null,
          requestName: context && index != null ? (context.requests[index]?.name ?? null) : null,
          requestIndex: context ? index : null,
          environment: context?.activeEnv ?? null,
          syntheticResponse: true,
          roots: [...get().workspaceRoots],
        });
        get().openScriptConsole({
          title: fresh.fileName,
          ranAt: Date.now(),
          logs: report.logs,
          traces: report.traces,
          error: report.error,
          durationMs: report.duration_ms,
        });
        if (report.error) {
          notify({
            level: "error",
            title: i18n.t("store.interceptorErrorTitle"),
            detail: describeRunError(report.error),
            source: i18n.t("source.run"),
          });
        }
      } catch (error) {
        notify({
          level: "error",
          title: i18n.t("store.requestFailedTitle"),
          detail: String(error),
          source: i18n.t("source.run"),
        });
      } finally {
        set({ running: false });
      }
    },

    async rerunHistory(id) {
      const { running, offline, history } = get();
      const guard = guardRun({ running, offline, hasTarget: true, tabIsHttp: true });
      // Fail fast before any backend I/O (same message as execute()).
      if (guard === "offline") {
        notify({
          level: "error",
          title: i18n.t("store.offlineTitle"),
          detail: i18n.t("store.offlineDetail"),
          source: i18n.t("source.run"),
        });
        return;
      }
      if (guard !== "allow") return;
      const entry = history.find((h) => h.id === id);
      if (!entry) return;
      const request = entry.result.request;

      // Re-read the source file: variables re-resolve against the
      // current environment and interceptors run — unlike a wire-truth
      // replay of the (possibly stale) recorded request.
      const openTab = get().tabs.find((t) => t.path === entry.path);
      let content: string;
      let environment: string | null;
      if (openTab && openTab.kind === "http") {
        content = openTab.content;
        environment = openTab.activeEnv;
      } else {
        try {
          const opened = await api.openFile(entry.path);
          content = opened.content;
          environment = entry.result.selected_environment;
        } catch (error) {
          notify({
            level: "error",
            title: i18n.t("store.sourceUnreadableTitle"),
            detail: String(error),
            source: i18n.t("source.run"),
          });
          return;
        }
      }

      // Re-parse the content about to run (an open tab's request list
      // may lag behind edits), then locate the recorded request in it
      // by the same rule that keys history entries.
      let summaries: RequestSummary[];
      try {
        summaries = await api.listRequests(entry.path, content);
      } catch {
        summaries = [];
      }
      const match = locateHistoryRequest(summaries, request);
      if (!match) {
        notify({
          level: "error",
          title: i18n.t("store.requestNotFoundTitle"),
          // Named blocks are identified by their name; only unnamed
          // ones are best described by what they send.
          detail: request.name || `${request.method} ${request.url}`,
          source: i18n.t("source.run"),
        });
        return;
      }
      await execute({
        index: match.index,
        all: false,
        target: { path: entry.path, content, environment },
      });
    },
  };
}
