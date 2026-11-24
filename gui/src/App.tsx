import { useEffect, useRef, useState, type CSSProperties, type PointerEvent as ReactPointerEvent } from "react";
import { WorkspaceTree } from "./components/WorkspaceTree";
import { RequestList } from "./components/RequestList";
import { EditorPane } from "./components/EditorPane";
import { ResponsePanel } from "./components/ResponsePanel";
import { SettingsModal } from "./components/SettingsModal";
import { StatusBar } from "./components/StatusBar";
import { ErrorBoundary } from "./components/ErrorBoundary";
import { useStore } from "./store";
import { isMockRequested, mockState } from "./mock";
import "./App.css";

/** Pane split sizes: persisted per user, defaults mirror App.css. */
const SPLIT_KEYS = {
  left: "httpc.splitLeft",
  right: "httpc.splitRight",
  bottom: "httpc.splitBottom",
} as const;
const SPLIT_DEFAULTS = { left: 248, right: 416 };
/** Keep the editor usable no matter how hard the rails are dragged. */
const EDITOR_MIN = 360;
const clamp = (v: number, min: number, max: number) =>
  Math.min(Math.max(v, min), Math.max(min, max));

interface Splits {
  left: number;
  right: number;
  /** Requests-section height; `null` = natural (content-driven) sizing. */
  bottom: number | null;
}

function readSplits(): Splits {
  const read = (key: string): number | null => {
    const value = Number(localStorage.getItem(key));
    return Number.isFinite(value) && value > 0 ? value : null;
  };
  const vw = window.innerWidth;
  let right = read(SPLIT_KEYS.right) ?? SPLIT_DEFAULTS.right;
  let left = read(SPLIT_KEYS.left) ?? SPLIT_DEFAULTS.left;
  // Stored sizes come from older window dimensions — re-clamp so the
  // editor always keeps its minimum width on restore.
  right = clamp(right, 260, vw - SPLIT_DEFAULTS.left - EDITOR_MIN);
  left = clamp(left, 200, vw - right - EDITOR_MIN);
  return { left, right, bottom: read(SPLIT_KEYS.bottom) };
}

function App() {
  const settingsOpen = useStore((s) => s.settingsOpen);
  const [splits, setSplits] = useState<Splits>(readSplits);
  const appRef = useRef<HTMLDivElement>(null);
  const railRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (isMockRequested()) {
      useStore.setState(mockState());
    } else {
      void useStore.getState().restoreSession();
    }
  }, []);

  /**
   * Pointer-captured drag on a split handle: the handle keeps the
   * pointer even over the editor, values update live through CSS vars,
   * and the result is persisted on release (double-click resets).
   */
  const startDrag = (
    kind: "left" | "right" | "bottom",
    event: ReactPointerEvent<HTMLDivElement>,
  ) => {
    if (event.button !== 0) return;
    event.preventDefault();
    const handle = event.currentTarget;
    handle.setPointerCapture(event.pointerId);

    const body = appRef.current;
    const rail = railRef.current;
    if (!body || !rail) return;
    const bodyWidth = body.clientWidth;
    const railHeight = rail.clientHeight;
    const x0 = event.clientX;
    const y0 = event.clientY;

    const naturalBottom =
      rail.querySelector<HTMLElement>(".request-rail")?.getBoundingClientRect()
        .height ?? 160;
    // Value at pointer-down: every move is measured from this, not
    // from the previous frame (avoids accumulating the delta twice).
    const startValue =
      kind === "left"
        ? splits.left
        : kind === "right"
          ? splits.right
          : (splits.bottom ?? naturalBottom);
    let latest = startValue;
    let moved = false;

    const onMove = (ev: PointerEvent) => {
      moved = true;
      if (kind === "left") {
        latest = clamp(
          startValue + (ev.clientX - x0),
          200,
          bodyWidth - splits.right - EDITOR_MIN,
        );
        setSplits((s) => ({ ...s, left: latest }));
      } else if (kind === "right") {
        latest = clamp(
          startValue - (ev.clientX - x0),
          260,
          bodyWidth - splits.left - EDITOR_MIN,
        );
        setSplits((s) => ({ ...s, right: latest }));
      } else {
        latest = clamp(startValue + (ev.clientY - y0), 100, railHeight - 140);
        setSplits((s) => ({ ...s, bottom: latest }));
      }
    };
    const finish = () => {
      handle.removeEventListener("pointermove", onMove);
      handle.removeEventListener("pointerup", finish);
      handle.removeEventListener("pointercancel", finish);
      document.body.classList.remove("splitting", "splitting-col", "splitting-row");
      if (moved) {
        localStorage.setItem(SPLIT_KEYS[kind], String(Math.round(latest)));
      }
    };
    handle.addEventListener("pointermove", onMove);
    handle.addEventListener("pointerup", finish);
    handle.addEventListener("pointercancel", finish);
    document.body.classList.add(
      "splitting",
      kind === "bottom" ? "splitting-row" : "splitting-col",
    );
  };

  const resetSplit = (kind: "left" | "right" | "bottom") => {
    localStorage.removeItem(SPLIT_KEYS[kind]);
    setSplits((s) =>
      kind === "bottom"
        ? { ...s, bottom: null }
        : { ...s, [kind]: SPLIT_DEFAULTS[kind] },
    );
  };

  const appStyle = {
    "--rail-left": `${splits.left}px`,
    "--rail-right": `${splits.right}px`,
  } as CSSProperties;
  const railStyle = (
    splits.bottom == null ? {} : {
      "--bottom-h": `${splits.bottom}px`,
      "--bottom-max": "none",
    }
  ) as CSSProperties;

  return (
    <div className="app">
      <div className="app-body" ref={appRef} style={appStyle}>
        <div className="left-rail" ref={railRef} style={railStyle}>
          <WorkspaceTree />
          <div
            className="split-h"
            role="separator"
            aria-orientation="horizontal"
            title="拖动调整工作区/请求列表高度（双击复位）"
            onPointerDown={(e) => startDrag("bottom", e)}
            onDoubleClick={() => resetSplit("bottom")}
          />
          <RequestList />
        </div>
        <EditorPane />
        <ResponsePanel />
        <div
          className="split-v"
          role="separator"
          aria-orientation="vertical"
          style={{ left: splits.left - 3 }}
          title="拖动调整左栏宽度（双击复位）"
          onPointerDown={(e) => startDrag("left", e)}
          onDoubleClick={() => resetSplit("left")}
        />
        <div
          className="split-v"
          role="separator"
          aria-orientation="vertical"
          style={{ right: splits.right - 3 }}
          title="拖动调整右栏宽度（双击复位）"
          onPointerDown={(e) => startDrag("right", e)}
          onDoubleClick={() => resetSplit("right")}
        />
      </div>
      <StatusBar />
      {/* Keyed by open-state: a crashed dialog resets on next open
          instead of staying broken for the whole session. */}
      <ErrorBoundary
        key={settingsOpen ? "settings-open" : "settings-closed"}
        fallback={(error) => (
          <div className="settings-error">
            设置界面出错：{String(error)}
            <div className="hint">重启应用或反馈此问题</div>
          </div>
        )}
      >
        <SettingsModal />
      </ErrorBoundary>
    </div>
  );
}

export default App;
