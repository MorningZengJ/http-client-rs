import { useEffect, useRef } from "react";
import { IconFileCode, IconSparkles } from "@tabler/icons-react";
import { useStore } from "../store";
import { useLayout } from "../layout";
import { formatBytes } from "../format";
import type { ExecResponse, RunResult } from "../types";

type RespView = "body" | "headers" | "cookies" | "logs";

/** Basename of an interceptor path for compact log origins. */
function fileBase(path: string): string {
  return path.split(/[\\/]/).pop() ?? path;
}

function statusClass(status: number): string {
  if (status >= 200 && status < 300) return "status-2xx";
  if (status >= 300 && status < 400) return "status-3xx";
  if (status >= 400 && status < 500) return "status-4xx";
  if (status >= 500) return "status-5xx";
  return "status-net";
}

function formatElapsed(elapsed: { secs: number; nanos: number }): string {
  const ms = elapsed.secs * 1000 + elapsed.nanos / 1_000_000;
  return ms < 1000 ? `${Math.round(ms)} ms` : `${(ms / 1000).toFixed(2)} s`;
}

function decodeBody(body: number[]): string {
  const text = new TextDecoder().decode(new Uint8Array(body));
  try {
    return JSON.stringify(JSON.parse(text), null, 2);
  } catch {
    return text;
  }
}

function Readout({ response }: { response: ExecResponse }) {
  return (
    <div className={`readout ${statusClass(response.status)}`}>
      <div className="status-line">
        <span className="code">{response.status}</span>
        <span className="reason">{response.reason}</span>
      </div>
      <div className="meta">
        <span>{formatElapsed(response.elapsed)}</span>
        <span className="sep">·</span>
        <span>{formatBytes(response.body.length)}</span>
        <span className="sep">·</span>
        <span>{response.headers.length} headers</span>
      </div>
      <span className="url" title={response.url}>
        {response.url}
      </span>
    </div>
  );
}

/** Response `Set-Cookie` headers as `name=value` rows with attributes. */
function CookiesList({ response }: { response: ExecResponse }) {
  const cookies = response.headers.filter(
    ([name]) => name.toLowerCase() === "set-cookie",
  );
  if (cookies.length === 0) {
    return (
      <div className="resp-empty">
        No cookies were returned in this response.
      </div>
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

function ResultBlock({
  result,
  label,
  view,
}: {
  result: RunResult;
  label: string;
  view: RespView;
}) {
  const { response, saved } = result;

  return (
    <>
      {label && <div className="panel-label">{label}</div>}
      <Readout response={response} />

      {view === "body" && (
        <>
          <div className="resp-section">
            <div className="body-block">
              <pre>{decodeBody(response.body)}</pre>
            </div>
          </div>
          {saved.map((file) => (
            <div key={file.path} className="saved-line">
              {file.written ? (
                <>
                  <span className="ok">saved</span> {file.path}
                </>
              ) : (
                <>kept (exists) {file.path}</>
              )}
            </div>
          ))}
        </>
      )}

      {view === "headers" && (
        <div className="resp-section">
          <div className="headers-list">
            {response.headers.map(([name, value]) => (
              <div key={name} className="header-line">
                <span className="h-name">{name}:</span>
                <span className="h-value">{value}</span>
              </div>
            ))}
          </div>
        </div>
      )}

      {view === "cookies" && (
        <div className="resp-section">
          <CookiesList response={response} />
        </div>
      )}

      {view === "logs" && (
        <div className="resp-section">
          {result.logs.length === 0 ? (
            <div className="resp-empty">
              No console output from interceptors in this run.
            </div>
          ) : (
            <div className="logs-list">
              {result.logs.map((entry, index) => (
                <div
                  key={index}
                  className={`log-line log-${entry.level}`}
                >
                  <span className="log-level">{entry.level}</span>
                  {entry.file && (
                    <span className="log-origin">
                      {fileBase(entry.file)}
                      {entry.phase ? ` · ${entry.phase}` : ""}
                    </span>
                  )}
                  <span className="log-msg">{entry.message}</span>
                </div>
              ))}
            </div>
          )}
        </div>
      )}
    </>
  );
}

export function ResponsePanel() {
  // The panels follow the globally selected history entry — never the
  // active tab — so file switches and Requests-list clicks cannot
  // disturb what is displayed here.
  const entry = useStore((s) =>
    s.history.find((h) => h.id === s.selectedHistoryId),
  );
  const running = useStore((s) => s.running);
  const results = entry ? [entry.result] : [];
  // Tab choice lives in the layout store so an edge move (remount)
  // doesn't reset the view.
  const view = useLayout((s) => s.respView);
  const setView = useLayout((s) => s.setRespView);

  // Snap back to Response only when a re-run refreshed the entry the
  // user is already looking at (same id, newer ranAt). Manually
  // switching entries keeps the current tab — comparing headers across
  // entries is a valid workflow. Seeded with the mounted values so
  // mounting over an entry is not mistaken for a refresh.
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
      <div className="resp-tabs" role="tablist" aria-label="Response views">
        <button
          type="button"
          role="tab"
          aria-selected={view === "body"}
          className={view === "body" ? "resp-tab active" : "resp-tab"}
          onClick={() => setView("body")}
        >
          Response
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={view === "headers"}
          className={view === "headers" ? "resp-tab active" : "resp-tab"}
          onClick={() => setView("headers")}
        >
          Headers
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={view === "cookies"}
          className={view === "cookies" ? "resp-tab active" : "resp-tab"}
          onClick={() => setView("cookies")}
        >
          Cookies
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={view === "logs"}
          className={view === "logs" ? "resp-tab active" : "resp-tab"}
          onClick={() => setView("logs")}
        >
          Logs
        </button>
      </div>
      <div className="response-scroll">
        {running && (
          <div className="resp-empty">
            Sending request<span className="k">…</span>
          </div>
        )}

        {!running && results.length === 0 && (
          <div className="resp-empty resp-empty-center">
            <div className="resp-empty-art" aria-hidden="true">
              <IconFileCode size={56} strokeWidth={1.25} />
              <IconSparkles size={18} className="spark" />
            </div>
            Select a <span className="k">history</span> entry to see its
            status, timing and body here.
          </div>
        )}

        {results.map((result, i) => (
          <ResultBlock
            key={i}
            result={result}
            view={view}
            label={results.length > 1 ? `Result ${i + 1}` : ""}
          />
        ))}
      </div>
    </aside>
  );
}
