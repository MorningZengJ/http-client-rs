import { useEffect, useRef } from "react";
import { IconSend, IconSparkles } from "@tabler/icons-react";
import { useStore } from "../store";
import { useLayout } from "../layout";
import {
  BodyView,
  HeaderTable,
  Pane,
  TabRow,
  parseCookieHeader,
} from "./ExchangeParts";
import type { RunResult } from "../types";

interface TabsProps {
  result: RunResult;
  running: boolean;
}

function RequestTabs({ result, running }: TabsProps) {
  const view = useLayout((s) => s.reqView);
  const setView = useLayout((s) => s.setReqView);
  const { request } = result;

  return (
    <>
      <TabRow
        label="Request views"
        value={view}
        onChange={setView}
        tabs={[
          { value: "headers", label: `Headers ${request.headers.length}` },
          { value: "body", label: "Body" },
          { value: "cookies", label: "Cookies" },
        ]}
      />
      <div className="resp-panes">
        <Pane active={view === "headers"}>
          <HeaderTable
            headers={request.headers}
            emptyText="No headers on this request."
          />
        </Pane>
        <Pane active={view === "body"}>
          {request.body == null || request.body === "" ? (
            <div className="resp-empty">This request has no body.</div>
          ) : (
            <BodyView raw={request.body} />
          )}
        </Pane>
        <Pane active={view === "cookies"}>
          <HeaderTable
            headers={parseCookieHeader(request.headers)}
            emptyText="No cookies on this request."
            mask={false}
          />
        </Pane>
        {running && (
          <div className="resp-overlay">
            <div className="resp-empty">
              Sending request<span className="k">…</span>
            </div>
          </div>
        )}
      </div>
    </>
  );
}

/**
 * Request inspector: tabs over the wire truth stored on the selected
 * history entry (`RunResult.request` — post-substitution, post-hook).
 * The displayed request follows `selectedHistoryId`, never the active
 * tab, so file switches and Requests-list clicks cannot disturb it.
 */
export function RequestPanel() {
  const entry = useStore((s) =>
    s.history.find((h) => h.id === s.selectedHistoryId),
  );
  const running = useStore((s) => s.running);
  const setView = useLayout((s) => s.setReqView);

  // Snap back to Headers only when a re-run refreshed the entry the
  // user is looking at (same id, newer ranAt) — mirrors ResponsePanel.
  const entryId = entry?.id ?? null;
  const ranAt = entry?.ranAt ?? null;
  const prev = useRef({ id: entryId, ranAt });
  useEffect(() => {
    if (entryId && entryId === prev.current.id && ranAt !== prev.current.ranAt) {
      setView("headers");
    }
    prev.current = { id: entryId, ranAt };
  }, [entryId, ranAt, setView]);

  return (
    <aside className="response-rail">
      {entry && <RequestTabs result={entry.result} running={running} />}

      {!entry && running && (
        <div className="resp-empty">
          Sending request<span className="k">…</span>
        </div>
      )}

      {!running && !entry && (
        <div className="resp-empty resp-empty-center">
          <div className="resp-empty-art" aria-hidden="true">
            <IconSend size={56} strokeWidth={1.25} />
            <IconSparkles size={18} className="spark" />
          </div>
          Select a <span className="k">history</span> entry to see the
          request that was sent.
        </div>
      )}
    </aside>
  );
}
