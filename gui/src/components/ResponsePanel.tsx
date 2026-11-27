import { useEffect, useRef } from "react";
import { IconFileCode, IconSparkles } from "@tabler/icons-react";
import { Trans, useTranslation } from "react-i18next";
import { useStore } from "../store";
import { useLayout } from "../layout";
import { decodeBody } from "../bytes";
import { BodyView, HeaderTable, Pane, TabRow } from "./ExchangeParts";
import { LogsView } from "./LogsView";
import type { ExecResponse, RunResult } from "../types";

/** Response `Set-Cookie` headers as `name=value` rows with attributes. */
function CookiesList({ response }: { response: ExecResponse }) {
  const { t } = useTranslation();
  const cookies = response.headers.filter(
    ([name]) => name.toLowerCase() === "set-cookie",
  );
  if (cookies.length === 0) {
    return (
      <div className="resp-empty">{t("responsePanel.noCookies")}</div>
    );
  }
  return (
    <div className="headers-list">
      {cookies.map(([, raw], index) => {
        const [pair, ...attrs] = raw.split(";");
        const eq = pair.indexOf("=");
        const name = (eq >= 0 ? pair.slice(0, eq) : pair).trim();
        const value = eq >= 0 ? pair.slice(eq + 1).trim() : "";
        const attributeText = attrs.map((attr) => attr.trim()).filter(Boolean);
        return (
          <div key={`${name}-${index}`} className="header-line">
            <span className="h-name">{name}:</span>
            <span className="h-value">
              {value}
              {attributeText.length > 0 && (
                <span className="cookie-attrs"> {attributeText.join(" · ")}</span>
              )}
            </span>
          </div>
        );
      })}
    </div>
  );
}

interface TabsProps {
  result: RunResult;
  running: boolean;
}

function ResponseTabs({ result, running }: TabsProps) {
  const { t } = useTranslation();
  const view = useLayout((s) => s.respView);
  const setView = useLayout((s) => s.setRespView);
  const { response } = result;

  return (
    <>
      <TabRow
        label={t("responsePanel.viewsAria")}
        value={view}
        onChange={setView}
        tabs={[
          { value: "body", label: t("responsePanel.body") },
          {
            value: "headers",
            label: t("responsePanel.headers", {
              count: response.headers.length,
            }),
          },
          { value: "cookies", label: t("responsePanel.cookies") },
          { value: "logs", label: t("responsePanel.logs") },
        ]}
      />
      <div className="resp-panes">
        <Pane active={view === "body"}>
          {response.body.length === 0 ? (
            <div className="resp-empty">{t("responsePanel.noBody")}</div>
          ) : (
            <BodyView raw={decodeBody(response.body)} />
          )}
        </Pane>
        <Pane active={view === "headers"}>
          <HeaderTable
            headers={response.headers}
            emptyText={t("responsePanel.noHeaders")}
          />
        </Pane>
        <Pane active={view === "cookies"}>
          <CookiesList response={response} />
        </Pane>
        <Pane active={view === "logs"}>
          <LogsView logs={result.logs} />
        </Pane>
        {running && (
          <div className="resp-overlay">
            <div className="resp-empty">
              {t("responsePanel.sendingPrefix")}
              <span className="k">…</span>
            </div>
          </div>
        )}
      </div>
    </>
  );
}

/**
 * Response inspector: Body / Headers / Cookies / Logs over the
 * selected history entry (never the active tab — file switches and
 * Requests-list clicks cannot disturb what is shown here).
 */
export function ResponsePanel() {
  const { t } = useTranslation();
  const entry = useStore((s) =>
    s.history.find((h) => h.id === s.selectedHistoryId),
  );
  const running = useStore((s) => s.running);
  // Tab choice lives in the layout store so an edge move (remount)
  // doesn't reset the view.
  const setView = useLayout((s) => s.setRespView);

  // Snap back to Body only when a re-run refreshed the entry the user
  // is already looking at (same id, newer ranAt). Manually switching
  // entries keeps the current tab — comparing headers across entries
  // is a valid workflow. Seeded with the mounted values so mounting
  // over an entry is not mistaken for a refresh.
  const entryId = entry?.id ?? null;
  const ranAt = entry?.ranAt ?? null;
  const prev = useRef({ id: entryId, ranAt });
  useEffect(() => {
    if (entryId && entryId === prev.current.id && ranAt !== prev.current.ranAt) {
      setView("body");
    }
    prev.current = { id: entryId, ranAt };
  }, [entryId, ranAt, setView]);

  return (
    <aside className="response-rail">
      {entry && <ResponseTabs result={entry.result} running={running} />}

      {!entry && running && (
        <div className="resp-empty">
          {t("responsePanel.sendingPrefix")}
          <span className="k">…</span>
        </div>
      )}

      {!running && !entry && (
        <div className="resp-empty resp-empty-center">
          <div className="resp-empty-art" aria-hidden="true">
            <IconFileCode size={56} strokeWidth={1.25} />
            <IconSparkles size={18} className="spark" />
          </div>
          <Trans
            i18nKey="responsePanel.selectHistory"
            components={{ k: <span className="k" /> }}
          />
        </div>
      )}
    </aside>
  );
}
