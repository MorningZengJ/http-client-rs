import { type CSSProperties } from "react";
import { ExchangePanel } from "./ExchangePanel";
import { HistoryPanel } from "./HistoryPanel";
import { useStore } from "../store";
import {
  EXCHANGE_MIN_W,
  HISTORY_DEFAULT_W,
  SPLITTER_W,
  useLayout,
} from "../layout";
import { startResize } from "../layoutDrag";

/**
 * The merged Exchange tool window: the persistent request-history list
 * on the left (the selection source) and the request/response inspector
 * on the right. Both halves share `selectedHistoryId` through the store,
 * so clicking a row immediately updates the inspection panes. The 7px
 * splitter persists its px width in `httpc.layout` (`historySize`).
 */
export function HistoryExchangePanel() {
  const historySize = useLayout((s) => s.historySize);
  const historyCount = useStore((s) => s.history.length);

  // Explicit px share (null = default); max-width reserves the Exchange
  // pane's minimum even when the merged tool is docked into a narrow
  // side rail.
  const historyStyle: CSSProperties = {
    flex: `0 0 ${historySize ?? HISTORY_DEFAULT_W}px`,
    maxWidth: `calc(100% - ${EXCHANGE_MIN_W + SPLITTER_W}px)`,
  };

  return (
    <div className="exchange-merged">
      <div className="exchange-hist" style={historyStyle}>
        <div className="hist-head">
          <span className="hist-title">History</span>
          <span className="hist-count" title={`${historyCount} 条历史记录`}>
            {historyCount}
          </span>
        </div>
        <HistoryPanel />
      </div>
      <div
        className="split-v stack-inline"
        data-split="history"
        role="separator"
        aria-orientation="vertical"
        title="拖动调整历史/详情宽度（双击复位）"
        onPointerDown={(e) => startResize("history", e)}
        onDoubleClick={() => useLayout.getState().clearHistorySize()}
      />
      <div className="exchange-detail">
        <ExchangePanel />
      </div>
    </div>
  );
}
