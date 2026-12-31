import { Fragment, memo, useEffect, type CSSProperties, type ReactElement } from "react";
import { useTranslation } from "react-i18next";
import { isTauri } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { WorkspaceTree } from "./components/WorkspaceTree";
import { RequestList } from "./components/RequestList";
import { EditorLayout } from "./components/EditorLayout";
import { HistoryExchangePanel } from "./components/HistoryExchangePanel";
import { ExternalConflictDialog } from "./components/ExternalConflictDialog";
import { NotificationBanners } from "./components/NotificationBanners";
import { NotificationsPanel } from "./components/NotificationsPanel";
import { ScriptConsole } from "./components/ScriptConsole";
import { StreamPanel } from "./components/StreamPanel";
import { api } from "./api";
import { StatusBar } from "./components/StatusBar";
import { TitleBar } from "./components/TitleBar";
import { UpdateBanner } from "./components/UpdateBanner";
import { UpdateDialog } from "./components/UpdateDialog";
import { BoundaryFallback, ErrorBoundary } from "./components/ErrorBoundary";
import { ToolStripe } from "./components/ToolStripe";
import { ToolWindow } from "./components/ToolWindow";
import { useStore } from "./store";
import type { StreamEventDto } from "./types";
import { matchCommand, resolveKeymap } from "./keymap/keymap";
import { useUpdates } from "./updates";
import { bumpDebug } from "./debug";
import { isMockRequested } from "./devMockGate";
import {
  BOTTOM_DEFAULT,
  EDGE_ZONES,
  STRIPE_W,
  TOOLS,
  ZONES,
  ZONE_EDGE,
  edgeTools,
  useLayout,
  type EdgeId,
  type ToolId,
  type ZoneId,
} from "./layout";
import { startResize } from "./layoutDrag";
import { loadPersistedModel, setBootstrapping, workspaceBridge } from "./workspaceBridge";
import { buildDefaultModel, normalizePersistedModel, reconcileModel } from "./workspaceModel";
import "./styles/index.css";

const PANEL_BY_TOOL: Record<ToolId, () => ReactElement> = {
  workspace: () => <WorkspaceTree />,
  requests: () => <RequestList />,
  response: () => <HistoryExchangePanel />,
  notifications: () => <NotificationsPanel />,
  console: () => <ScriptConsole />,
  streams: () => <StreamPanel />,
};

/**
 * One tool panel as a memoized component: resizing a splitter re-renders
 * `App` on every pointer move, but a panel whose tool id did not change
 * must not re-render with it.
 */
const ToolPanel = memo(function ToolPanel({ id }: { id: ToolId }) {
  return PANEL_BY_TOOL[id]();
});

/** Visible tools on a zone, in stack order. */
function visibleIn(
  zones: Record<ZoneId, ToolId[]>,
  visible: Record<ToolId, boolean>,
  zone: ZoneId,
): ToolId[] {
  return zones[zone].filter((id) => visible[id]);
}

/** Does any zone of this edge have a visible tool? */
function edgeHasVisible(
  zones: Record<ZoneId, ToolId[]>,
  visible: Record<ToolId, boolean>,
  edge: EdgeId,
): boolean {
  return EDGE_ZONES[edge].some((z) => visibleIn(zones, visible, z).length > 0);
}

/** Inline flex share for one tool window inside its zone stack. */
function toolStyle(
  horizontal: boolean,
  index: number,
  id: ToolId,
  stackSize: Partial<Record<ToolId, number>>,
): CSSProperties {
  if (horizontal) {
    if (index === 0) return { flex: "1 1 auto", minWidth: 0 };
    const explicit = stackSize[id];
    if (explicit != null) return { flex: `0 0 ${explicit}px`, minWidth: 0 };
    return { flex: "1 1 0", minWidth: 0 };
  }
  if (index === 0) return { flex: "1 1 auto", minHeight: 0 };
  const explicit = stackSize[id];
  if (explicit != null) return { flex: `0 0 ${explicit}px`, minHeight: 0 };
  return { flex: "0 1 auto", minHeight: 0 };
}

/** Inline flex share for one zone inside its edge. */
function zoneStyle(
  edge: EdgeId,
  zone: ZoneId,
  bothVisible: boolean,
  zoneSize: { left: number | null; right: number | null; bottom: number | null },
): CSSProperties {
  const horizontal = edge === "bottom";
  if (!bothVisible) {
    return horizontal ? { flex: "1 1 auto", minWidth: 0 } : { flex: "1 1 auto", minHeight: 0 };
  }
  const second = EDGE_ZONES[edge][1];
  if (zone === second) {
    const explicit = zoneSize[edge];
    if (explicit != null) {
      return horizontal
        ? { flex: `0 0 ${explicit}px`, minWidth: 0 }
        : { flex: `0 0 ${explicit}px`, minHeight: 0 };
    }
    // Natural: vertical edges cap the lower zone at 42% (legacy request
    // rail); the bottom edge splits evenly.
    return horizontal
      ? { flex: "1 1 0", minWidth: 0 }
      : { flex: "0 1 auto", maxHeight: "42%", minHeight: 0 };
  }
  // First zone: absorb slack (vertical) or share equally (bottom natural).
  if (horizontal && zoneSize[edge] == null) {
    return { flex: "1 1 0", minWidth: 0 };
  }
  return horizontal ? { flex: "1 1 auto", minWidth: 0 } : { flex: "1 1 auto", minHeight: 0 };
}

/** Highlighted dock blocks + ghost chip while a header/icon drag is live. */
function MoveOverlay() {
  const { t } = useTranslation();
  const drag = useLayout((s) => s.drag);
  if (!drag) return null;
  const meta = TOOLS[drag.id];
  const Icon = meta.icon;
  return (
    <>
      <div className="move-overlay" aria-hidden>
        {drag.rects &&
          ZONES.map((zone) => {
            const r = drag.rects![zone];
            return (
              <div
                key={zone}
                data-zone={zone}
                className={drag.zone === zone ? "drop-zone hot" : "drop-zone"}
                style={{ left: r.x, top: r.y, width: r.w, height: r.h }}
              />
            );
          })}
      </div>
      <div className="move-ghost" style={{ left: drag.x, top: drag.y }}>
        <Icon size={14} />
        {t(meta.titleKey)}
      </div>
    </>
  );
}

function App() {
  const { t } = useTranslation();
  const settingsLoaded = useStore((s) => s.settings !== null);
  const zones = useLayout((s) => s.zones);
  const visible = useLayout((s) => s.visible);
  const edgeSize = useLayout((s) => s.edgeSize);
  const zoneSize = useLayout((s) => s.zoneSize);
  const stackSize = useLayout((s) => s.stackSize);

  useEffect(() => {
    let cancelled = false;
    const bootstrap = async () => {
      // The `import.meta.env.DEV` guard must sit at the call site: Vite
      // replaces it with `false`, so Rollup drops the dynamic import and
      // never emits the mock-data chunk in production.
      if (import.meta.env.DEV && isMockRequested()) {
        const { mockNotifications, mockState } = await import("./mock");
        const seeded = mockState();
        useStore.setState(seeded);
        mockNotifications();
        // Seed the workspace with the mock files (single window).
        workspaceBridge.setModel(
          buildDefaultModel(
            (seeded.tabs ?? []).map((tab) => tab.path),
            seeded.activePath ?? null,
          ),
        );
        return;
      }
      // The layout is restored only after the session's tabs are open:
      // the persisted model is sanitized against them, so a file deleted
      // since the last run simply drops out of its window. Tabs added
      // while restoring must not overwrite the persisted layout first,
      // hence the bootstrapping flag.
      setBootstrapping(true);
      try {
        await useStore.getState().restoreSession();
        if (cancelled) return;
        const knownPaths = new Set(useStore.getState().tabs.map((tab) => tab.path));
        const persisted = loadPersistedModel();
        const restored = normalizePersistedModel(persisted, knownPaths);
        const model = restored ?? buildDefaultModel([], null);
        workspaceBridge.setModel(reconcileModel(model, [...knownPaths]));
      } finally {
        setBootstrapping(false);
      }
    };
    void bootstrap();
    return () => {
      cancelled = true;
    };
  }, []);

  // Updater state is independent of the workspace session. Initialize
  // once, then check a few seconds after settings are known; the update
  // store de-dupes StrictMode's double effects and honors the setting.
  useEffect(() => {
    if (!isTauri() || isMockRequested()) return;
    void useUpdates.getState().init();
  }, []);

  useEffect(() => {
    if (!isTauri() || isMockRequested() || !settingsLoaded) return;
    const timer = window.setTimeout(() => {
      void useUpdates.getState().autoCheck("startup");
    }, 4000);
    return () => window.clearTimeout(timer);
  }, [settingsLoaded]);

  // Live workspace refresh: the Rust watcher emits after tree-shape
  // changes. Focus/visibility are cheap fallbacks for missed events.
  // `file-changed` carries paths whose content may have changed; the
  // store decides whether any open tab needs a reload or a conflict
  // prompt. Tauri focus/close events also drive IDEA-style saving.
  useEffect(() => {
    if (!isTauri() || isMockRequested()) return;
    // A webview reload loses the Stream panel's session list; close the
    // backend connections it can no longer show or stop.
    void api.streamCloseAll().catch(() => {
      /* no streams yet, or the command is unavailable */
    });
    let disposed = false;
    const stops: UnlistenFn[] = [];
    const keep = (stop: UnlistenFn) => {
      if (disposed) stop();
      else stops.push(stop);
    };

    void listen("workspace-changed", () => {
      bumpDebug("watcherEvents");
      useStore.getState().scheduleWorkspaceRefresh();
      // Covers renames and watcher overflows; content events have their
      // own path list, so this is only a cheap superset.
      useStore.getState().checkExternalTabs();
    })
      .then(keep)
      .catch(() => {
        /* watcher unavailable: the focus fallback still refreshes */
      });
    void listen<string[]>("file-changed", (event) => {
      bumpDebug("watcherEvents");
      bumpDebug("fileChanges");
      useStore.getState().handleFileChanges(event.payload);
    })
      .then(keep)
      .catch(() => {
        /* watcher unavailable: the focus fallback still checks */
      });

    void listen<StreamEventDto>("stream-event", (event) => {
      useStore.getState().applyStreamEvent(event.payload);
    })
      .then(keep)
      .catch(() => {
        /* no live stream panel without the desktop backend */
      });

    const appWindow = getCurrentWindow();
    void appWindow
      .onFocusChanged(({ payload: focused }) => {
        if (focused) useStore.getState().checkExternalTabs();
        else void useStore.getState().saveAllDirty();
      })
      .then(keep)
      .catch(() => {
        /* no window events (mock/browser): Ctrl+S still saves */
      });

    let closing = false;
    void appWindow
      .onCloseRequested(async (event) => {
        // Always intercept: dirty buffers and pending merge conflicts
        // may need the user. `flushBeforeClose` is the single decision.
        event.preventDefault();
        if (closing) return;
        closing = true;
        try {
          if (await useStore.getState().flushBeforeClose()) {
            await appWindow.destroy();
          } else {
            closing = false;
          }
        } catch {
          closing = false;
        }
      })
      .then(keep)
      .catch(() => {
        /* closing without the flush is the pre-existing behavior */
      });

    // Coming back to the window reconciles open tabs as well as the tree:
    // a missed or coalesced `file-changed` event must not leave a stale
    // buffer on screen.
    const onFocus = () => {
      useStore.getState().scheduleWorkspaceRefresh();
      useStore.getState().checkExternalTabs();
    };
    const onVisibility = () => {
      if (document.visibilityState === "visible") onFocus();
    };
    window.addEventListener("focus", onFocus);
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      disposed = true;
      for (const stop of stops) stop();
      window.removeEventListener("focus", onFocus);
      document.removeEventListener("visibilitychange", onVisibility);
    };
  }, []);

  // One capture-phase dispatcher for every global shortcut (settings →
  // 快捷键): tool windows, workspace delete undo/redo, and save. Bindings
  // are read per event, so saving the settings page applies immediately.
  // The key-recorder guard must run first: a recorder focused in
  // Settings must be able to capture Ctrl+S / Alt+1 as bindings.
  useEffect(() => {
    let busyDelete = false;
    const onKey = (e: KeyboardEvent) => {
      if (e.isComposing || e.repeat) return;
      const target = e.target instanceof Element ? e.target : null;
      if (target?.closest("[data-keybinding-recorder]")) return;

      const store = useStore.getState();
      const command = matchCommand(e, "global", resolveKeymap(store.settings));
      if (!command) return;

      if (command === "save") {
        // Saving behind a modal (import/delete/update) is surprising;
        // keep the dialog's own Enter/Esc flow authoritative.
        if (target?.closest("[role='dialog'], [role='menu']")) return;
        e.preventDefault();
        e.stopPropagation();
        if (store.settingsActive) {
          const save = useStore.getState().settingsSave;
          if (save) void save();
        } else {
          void useStore.getState().save();
        }
        return;
      }

      if (command === "open_settings") {
        // Opening Settings behind a modal/menu is surprising; keep the
        // overlay's own keyboard flow authoritative, like save above.
        if (target?.closest("[role='dialog'], [role='menu']")) return;
        e.preventDefault();
        e.stopPropagation();
        store.openSettings();
        return;
      }

      // Settings owns the keyboard while it is open (the recorder
      // already claimed its keys above).
      if (store.settingsActive) return;

      if (command === "workspace_undo_delete" || command === "workspace_redo_delete") {
        // Monaco and text fields keep their own undo; dialogs/menus
        // keep theirs. Only the workspace deletion stack is affected.
        if (
          target?.closest(
            ".monaco-editor, input, textarea, select, [contenteditable='true'], [role='dialog'], [role='menu']",
          )
        ) {
          return;
        }
        e.preventDefault();
        e.stopPropagation();
        if (busyDelete) return;
        busyDelete = true;
        const undo = command === "workspace_undo_delete";
        void (undo ? store.undoWorkspaceDelete() : store.redoWorkspaceDelete()).finally(() => {
          busyDelete = false;
        });
        return;
      }

      if (command.startsWith("tool_")) {
        const toolId = command.slice("tool_".length) as ToolId;
        if (!(toolId in TOOLS)) return;
        e.preventDefault();
        e.stopPropagation();
        useLayout.getState().toggleTool(toolId);
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, []);

  // Window resizes re-negotiate edge widths so the editor keeps its min.
  useEffect(() => {
    const onResize = () => useLayout.getState().reclamp();
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, []);

  const appStyle = {
    "--rail-left": `${edgeSize.left}px`,
    "--rail-right": `${edgeSize.right}px`,
  } as CSSProperties;

  /** One zone: wrapper + tool windows + intra-zone stack splitters. */
  const renderZone = (zone: ZoneId) => {
    const tools = visibleIn(zones, visible, zone);
    if (tools.length === 0) return null;
    const edge = ZONE_EDGE[zone];
    const horizontal = edge === "bottom";
    // A zone only shares the edge with its sibling when BOTH zones actually
    // render a visible tool. Otherwise an explicit zoneSize (e.g. a stale
    // bottom drag) would fix this zone to N px and leave a blank gap next
    // to the merged Exchange window.
    const bothVisible = EDGE_ZONES[edge].every((z) => visibleIn(zones, visible, z).length > 0);
    return (
      <div
        className="tool-zone"
        data-zone={zone}
        style={zoneStyle(edge, zone, bothVisible, zoneSize)}
      >
        {tools.map((id, i) => (
          <Fragment key={id}>
            {i > 0 && (
              <div
                className={horizontal ? "split-v stack-inline" : "split-h"}
                data-split="stack"
                role="separator"
                aria-orientation={horizontal ? "vertical" : "horizontal"}
                title={horizontal ? t("app.splitter.stackWidth") : t("app.splitter.stackHeight")}
                onPointerDown={(e) => startResize({ kind: "stack", zone, tool: id }, e)}
                onDoubleClick={() => useLayout.getState().clearStackSize(id)}
              />
            )}
            <ToolWindow id={id} zone={zone} style={toolStyle(horizontal, i, id, stackSize)}>
              {/* A crashing panel must not take down the editor or the
                  other tool windows; hiding/showing remounts it. */}
              <ErrorBoundary key={id} fallback={(error) => <BoundaryFallback error={error} />}>
                <ToolPanel id={id} />
              </ErrorBoundary>
            </ToolWindow>
          </Fragment>
        ))}
      </div>
    );
  };

  /** The zone splitter between an edge's two zones (both must be visible). */
  const renderZoneSplit = (edge: EdgeId) => {
    const [first, second] = EDGE_ZONES[edge];
    const bothVisible =
      visibleIn(zones, visible, first).length > 0 && visibleIn(zones, visible, second).length > 0;
    if (!bothVisible) return null;
    const horizontal = edge === "bottom";
    return (
      <div
        className={horizontal ? "split-v stack-inline" : "split-h"}
        data-split="zone"
        role="separator"
        aria-orientation={horizontal ? "vertical" : "horizontal"}
        title={horizontal ? t("app.splitter.zoneWidth") : t("app.splitter.zoneHeight")}
        onPointerDown={(e) => startResize({ kind: "zone", edge }, e)}
        onDoubleClick={() => useLayout.getState().clearZoneSize(edge)}
      />
    );
  };

  const leftAssigned = edgeTools({ zones }, "left").length > 0;
  const rightAssigned = edgeTools({ zones }, "right").length > 0;
  const bottomAssigned = edgeTools({ zones }, "bottom").length > 0;
  const leftVisible = edgeHasVisible(zones, visible, "left");
  const rightVisible = edgeHasVisible(zones, visible, "right");
  const bottomVisible = edgeHasVisible(zones, visible, "bottom");

  return (
    <div className="app">
      <TitleBar />
      <div className="app-body" style={appStyle}>
        <div className="main-row">
          {leftAssigned && (
            <div className="edge edge-left">
              <ToolStripe edge="left" />
              {leftVisible && (
                <div className="left-rail">
                  {renderZone("leftTop")}
                  {renderZoneSplit("left")}
                  {renderZone("leftBottom")}
                </div>
              )}
            </div>
          )}
          {leftVisible && (
            <div
              className="split-v"
              data-split="left"
              role="separator"
              aria-orientation="vertical"
              style={{ left: STRIPE_W + edgeSize.left - 3 }}
              title={t("app.splitter.left")}
              onPointerDown={(e) => startResize("left", e)}
              onDoubleClick={() => useLayout.getState().resetEdge("left")}
            />
          )}

          <EditorLayout />

          {rightVisible && (
            <div
              className="split-v"
              data-split="right"
              role="separator"
              aria-orientation="vertical"
              style={{ right: STRIPE_W + edgeSize.right - 3 }}
              title={t("app.splitter.right")}
              onPointerDown={(e) => startResize("right", e)}
              onDoubleClick={() => useLayout.getState().resetEdge("right")}
            />
          )}
          {rightAssigned && (
            <div className="edge edge-right">
              {rightVisible && (
                <div className="edge-stack">
                  {renderZone("rightTop")}
                  {renderZoneSplit("right")}
                  {renderZone("rightBottom")}
                </div>
              )}
              <ToolStripe edge="right" />
            </div>
          )}
        </div>

        {bottomVisible && (
          <div
            className="split-h"
            data-split="bottom"
            role="separator"
            aria-orientation="horizontal"
            title={t("app.splitter.bottom")}
            onPointerDown={(e) => startResize("bottom", e)}
            onDoubleClick={() => useLayout.getState().resetEdge("bottom")}
          />
        )}
        {bottomAssigned && (
          <div
            className="edge edge-bottom"
            style={bottomVisible ? { height: edgeSize.bottom ?? BOTTOM_DEFAULT } : undefined}
          >
            {bottomVisible && (
              <div className="edge-stack">
                {renderZone("bottomLeft")}
                {renderZoneSplit("bottom")}
                {renderZone("bottomRight")}
              </div>
            )}
            <ToolStripe edge="bottom" />
          </div>
        )}

        <MoveOverlay />
      </div>
      <StatusBar />
      <NotificationBanners />
      <UpdateBanner />
      {/* A broken update dialog must not block the editor: fail closed. */}
      <ErrorBoundary fallback={() => null}>
        <UpdateDialog />
      </ErrorBoundary>
      <ErrorBoundary fallback={(error) => <BoundaryFallback error={error} />}>
        <ExternalConflictDialog />
      </ErrorBoundary>
    </div>
  );
}

export default App;
