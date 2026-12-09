import { lazy, memo, Suspense, useEffect, type PointerEvent as ReactPointerEvent } from "react";
import { useTranslation } from "react-i18next";
import {
  Separator,
  Workspace,
  useWorkspaceRef,
  type BeforeModelChangeArgs,
  type TabNode,
  type WorkspaceChangedMeta,
  type WorkspaceModel,
} from "react-resizable-panels";
import { useStore } from "../store";
import {
  flushPersist,
  schedulePersist,
  setFocusedTabsetId,
  setWorkspaceRef,
  workspaceBridge,
} from "../workspaceBridge";
import {
  buildDefaultModel,
  decideCloseInterception,
  findSelectedTab,
  findSelectedTabInTabset,
  hasSettingsTab,
  type TabData,
} from "../workspaceModel";
import { BoundaryFallback, ErrorBoundary } from "./ErrorBoundary";
import { WorkspaceTab } from "./WorkspaceTab";
import { TabsetToolbar } from "./TabsetToolbar";
import { Hint } from "./Hint";

// The editor stack (Monaco, theme, language registration) is the largest
// dependency in the app. Split it out so the shell paints first; the
// chunk downloads the first time a tab is shown.
const TabContent = lazy(() =>
  import("./TabContent").then((module) => ({ default: module.TabContent })),
);

// The initial layout before the startup restore replaces it; the Workspace
// only reads `defaultModel` on mount.
const INITIAL_MODEL = buildDefaultModel([], null);

/**
 * Renders the editor workspace. The react-resizable-panels Workspace is
 * the single source of truth for the editor layout (tabsets, splits,
 * drag and drop); the store keeps the file buffers and the Settings
 * flags. Model changes are mirrored back into the store via
 * `syncFromModel`, and user-initiated closes are intercepted so file
 * saves and the Settings dirty prompt keep their store-owned flows.
 */
export const EditorLayout = memo(function EditorLayout() {
  const { t } = useTranslation();
  const ref = useWorkspaceRef<TabData, unknown>();
  const syncFromModel = useStore((s) => s.syncFromModel);
  const closeTab = useStore((s) => s.closeTab);
  const requestCloseSettings = useStore((s) => s.requestCloseSettings);

  useEffect(() => {
    setWorkspaceRef(ref.current);
    return () => setWorkspaceRef(null);
  }, [ref]);

  // The debounced layout write must not lose the last change when the
  // window closes.
  useEffect(() => {
    window.addEventListener("beforeunload", flushPersist);
    return () => window.removeEventListener("beforeunload", flushPersist);
  }, []);

  /** Write one selected tab into the store (never the other way around —
   *  that would form a loop). Returns the tab. */
  const applySelectedTab = (model: WorkspaceModel<TabData>, selected: TabNode<TabData> | null) => {
    const isSettings = selected?.data.kind === "settings";
    syncFromModel({
      activePath: isSettings ? null : (selected?.id ?? null),
      settingsOpen: hasSettingsTab(model),
      settingsActive: isSettings,
    });
    return selected;
  };

  /** Mirror the workspace model's active file / Settings state into the
   *  store after a model change (tab clicks, drags, closes, restore). */
  const syncModelState = (model: WorkspaceModel<TabData>) =>
    applySelectedTab(model, findSelectedTab(model, workspaceBridge.getActiveTabsetId()));

  /** Pointer focus of one pane identified from the DOM. A pane that no
   *  longer exists, or shows no tab, must not clear the active file. */
  const syncTabsetState = (model: WorkspaceModel<TabData>, tabsetId: string) => {
    const selected = findSelectedTabInTabset(model, tabsetId);
    return selected ? applySelectedTab(model, selected) : null;
  };

  const onModelChanged = (model: WorkspaceModel<TabData>, meta: WorkspaceChangedMeta) => {
    schedulePersist(model);
    // Imperative changes are initiated by the store (open/close/select),
    // which has already set the matching active file and Settings flags.
    // Reading them back from the "active tabset" would be wrong there:
    // an imperative selectTab doesn't move the library's active tabset.
    // User interactions and the startup model restore are mirrored.
    if (meta.isUserInteraction || meta.reason === "set-model") {
      syncModelState(model);
    }
  };

  // Clicking anywhere in a pane focuses it and makes the workspace tree
  // select the pane's file — IDEA's always-select-opened-file covers
  // clicks on the editor content, not only the tab strip.
  //
  // The focused pane is read from the DOM (`data-tabset-id`), not from
  // the library's active tabset: tab content is portaled out of the
  // Workspace's React branch, so pointerdowns inside it never traverse
  // the TabsetView that maintains that library state (it would stay
  // stale). The DOM ancestor chain still contains the tabset root.
  //
  // Tab presses only record the focused pane: the library selects a tab
  // on click (not pointerdown), so syncing now would briefly surface
  // the pane's previously selected tab; the tab click itself drives the
  // store (see WorkspaceTab).
  const syncFocusedTabset = (event: ReactPointerEvent<HTMLDivElement>) => {
    const target = event.target as Element;
    const tabsetId = target.closest("[data-tabset-id]")?.getAttribute("data-tabset-id") ?? null;
    // New tabs follow the last pane the user pressed in, including
    // panes the library's own active-tabset tracking misses.
    if (tabsetId) setFocusedTabsetId(tabsetId);
    if (!tabsetId) return;
    if (target.closest("[data-tab]")) return;
    const model = workspaceBridge.getModel();
    if (!model) return;
    // Synchronous (no timer): click handlers that read the global active
    // file — toolbar Run all, gutter run — must see the new selection.
    const selected = syncTabsetState(model, tabsetId);
    if (selected?.data.kind === "file") {
      useStore.getState().selectInTree(selected.id);
    }
  };

  const onBeforeModelChange = (args: BeforeModelChangeArgs<TabData, unknown>) => {
    if (args.reason !== "close") return undefined;
    const decision = decideCloseInterception(args.removedTabs);
    if (!decision.block) return undefined;
    // Route every removed tab through the store's async flows instead of
    // letting the workspace drop them directly.
    for (const route of decision.route) {
      if (route.kind === "settings") void requestCloseSettings();
      else void closeTab(route.path);
    }
    return false;
  };

  const renderEmptyTabset = () => (
    <div className="editor-empty">
      <div className="mark">httpc</div>
      <p>{t("editor.emptyTitle")}</p>
      <div className="hint">{t("editor.emptyHint")}</div>
    </div>
  );

  return (
    <div className="editor-layout" onPointerDownCapture={syncFocusedTabset}>
      <Workspace
        defaultModel={INITIAL_MODEL}
        workspaceRef={ref}
        onModelChanged={onModelChanged}
        onBeforeModelChange={onBeforeModelChange}
        renderTab={(tab, props) => <WorkspaceTab tab={tab} {...props} />}
        renderTabContent={(tab) => (
          // One boundary per tab: a crash in Monaco/settings shows the
          // fallback in that panel and leaves the other tabs alive.
          <ErrorBoundary key={tab.id} fallback={(error) => <BoundaryFallback error={error} />}>
            <Suspense fallback={<div className="editor-empty">{t("editor.loading")}</div>}>
              <TabContent tab={tab} />
            </Suspense>
          </ErrorBoundary>
        )}
        renderTabsetToolbar={(tabset) => <TabsetToolbar tabset={tabset} />}
        renderSeparator={() => (
          <Hint label={t("app.splitter.editor")}>
            <Separator />
          </Hint>
        )}
        renderEmptyTabset={renderEmptyTabset}
        // Keep hidden tabs mounted: cursor, scroll and undo history then
        // survive tab switches and tab moves without remounts.
        hiddenTabBehavior="keep-mounted"
        lazyTabContent
        classNames={{
          tabset: "ws-tabset",
          header: "ws-header",
          tabList: "ws-tab-list",
          tab: "ws-tab",
          toolbar: "ws-toolbar",
          tabPanels: "ws-tab-panels",
          tabContent: "ws-tab-content",
          dropIndicator: "ws-drop-indicator",
          dragPreview: "ws-drag-preview",
          split: "ws-split",
        }}
      />
    </div>
  );
});
