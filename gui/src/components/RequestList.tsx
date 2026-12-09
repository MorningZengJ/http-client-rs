import { useRef } from "react";
import { Trans, useTranslation } from "react-i18next";
import { useShallow } from "zustand/react/shallow";
import { useVirtualizer } from "@tanstack/react-virtual";
import { activeTabMeta, useStore } from "../store";
import type { RequestSummary } from "../types";
import { LIST_OVERSCAN, virtualRowStyle } from "../virtualList";
import { Hint } from "./Hint";

/** Below this many requests the plain list renders. */
const VIRTUALIZE_AFTER = 60;

export function RequestList() {
  const { t } = useTranslation();
  const tab = useStore(useShallow(activeTabMeta));
  const selectRequest = useStore((s) => s.selectRequest);

  const requests = tab?.requests ?? [];
  const selectedIndex = tab?.selectedIndex ?? null;
  const virtual = requests.length > VIRTUALIZE_AFTER;
  const scrollRef = useRef<HTMLElement | null>(null);

  const virtualizer = useVirtualizer({
    count: requests.length,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => 54,
    overscan: LIST_OVERSCAN,
    getItemKey: (index) => `${requests[index].line}-${index}`,
  });

  const renderRow = (request: RequestSummary, index: number) => {
    const title = request.name ?? request.url;
    const sub = request.name ? request.url : "";
    const hint = t("requestList.rowHint");
    return (
      <Hint key={`${request.line}-${index}`} label={`${title} — ${hint}`}>
        <button
          type="button"
          className={`request-row method-${request.method} ${
            index === selectedIndex ? "selected" : ""
          }`}
          aria-label={`${request.method} ${title}`}
          onClick={() => selectRequest(index)}
        >
          <span className="method-rule" aria-hidden />
          <span className="verb">{request.method}</span>
          <span className="req-name">
            <span className="title">{title}</span>
            {sub && <span className="sub">{sub}</span>}
          </span>
        </button>
      </Hint>
    );
  };

  return (
    <aside className="request-rail" ref={scrollRef}>
      {!tab && (
        <div className="rail-empty">
          <Trans i18nKey="requestList.openFile" components={{ b: <strong /> }} />
        </div>
      )}

      {tab?.kind === "env" && (
        <div className="rail-empty">
          <Trans i18nKey="requestList.envFile" components={{ b: <strong /> }} />
        </div>
      )}

      {(tab?.kind === "file" || tab?.kind === "interceptor" || tab?.kind === "headers") && (
        <div className="rail-empty">
          <Trans i18nKey="requestList.noRequests" components={{ b: <strong /> }} />
        </div>
      )}

      {tab?.kind === "http" && requests.length === 0 && (
        <div className="rail-empty">
          <Trans i18nKey="requestList.empty" components={{ b: <strong /> }} />
        </div>
      )}

      {tab?.kind === "http" &&
        requests.length > 0 &&
        (virtual ? (
          <div style={{ height: virtualizer.getTotalSize(), position: "relative" }}>
            {virtualizer.getVirtualItems().map((item) => (
              <div
                key={item.key}
                data-index={item.index}
                ref={virtualizer.measureElement}
                style={virtualRowStyle(item)}
              >
                {renderRow(requests[item.index], item.index)}
              </div>
            ))}
          </div>
        ) : (
          requests.map(renderRow)
        ))}
    </aside>
  );
}
