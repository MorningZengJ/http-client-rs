import { IconSend, IconSparkles } from "@tabler/icons-react";
import { useStore } from "../store";
import { formatBytes } from "../format";
import type { RunResult } from "../types";

/**
 * The request exactly as it went out — `RunResult.request` is stored
 * after variable substitution and `onRequest` hooks, so what you read
 * here is the wire truth, not the editor text.
 */
function decodeBody(body: string): string {
  try {
    return JSON.stringify(JSON.parse(body), null, 2);
  } catch {
    return body;
  }
}

function bodySize(body: string | null): number {
  if (body == null) return 0;
  return new TextEncoder().encode(body).length;
}

function RequestBlock({
  result,
  label,
}: {
  result: RunResult;
  label: string;
}) {
  const { request } = result;
  const flags = [
    request.flags.no_redirect && "no-redirect",
    request.flags.no_cookie_jar && "no-cookie-jar",
    request.flags.no_auto_encoding && "no-auto-encoding",
  ].filter((flag): flag is string => Boolean(flag));

  return (
    <>
      {label && <div className="panel-label">{label}</div>}
      <div className={`readout req-readout method-${request.method}`}>
        <div className="status-line">
          <span className="verb">{request.method}</span>
          {request.name && <span className="req-name">{request.name}</span>}
        </div>
        <div className="meta">
          <span>{formatBytes(bodySize(request.body))}</span>
          <span className="sep">·</span>
          <span>{request.headers.length} headers</span>
          {flags.map((flag) => (
            <span key={flag}>
              <span className="sep">·</span>
              <span className="flag">{flag}</span>
            </span>
          ))}
          {result.selected_environment && (
            <>
              <span className="sep">·</span>
              <span>env {result.selected_environment}</span>
            </>
          )}
        </div>
        <span className="url" title={request.url}>
          {request.url}
        </span>
      </div>

      <div className="resp-section">
        <div className="headers-list">
          {request.headers.length === 0 ? (
            <div className="resp-empty">No headers on this request.</div>
          ) : (
            request.headers.map(([name, value], index) => (
              <div key={`${name}-${index}`} className="header-line">
                <span className="h-name">{name}:</span>
                <span className="h-value">{value}</span>
              </div>
            ))
          )}
        </div>
      </div>

      <div className="resp-section">
        <div className="body-block">
          {request.body == null || request.body === "" ? (
            <div className="resp-empty">This request has no body.</div>
          ) : (
            <pre>{decodeBody(request.body)}</pre>
          )}
        </div>
      </div>
    </>
  );
}

export function RequestPanel() {
  // Same decoupling as ResponsePanel: the displayed request comes from
  // the selected history entry, not the active tab.
  const entry = useStore((s) =>
    s.history.find((h) => h.id === s.selectedHistoryId),
  );
  const running = useStore((s) => s.running);
  const results = entry ? [entry.result] : [];

  return (
    <aside className="response-rail">
      <div className="response-scroll">
        {running && (
          <div className="resp-empty">
            Sending request<span className="k">…</span>
          </div>
        )}

        {!running && results.length === 0 && (
          <div className="resp-empty resp-empty-center">
            <div className="resp-empty-art" aria-hidden="true">
              <IconSend size={56} strokeWidth={1.25} />
              <IconSparkles size={18} className="spark" />
            </div>
            Select a <span className="k">history</span> entry to see the
            request that was sent.
          </div>
        )}

        {results.map((result, i) => (
          <RequestBlock
            key={i}
            result={result}
            label={results.length > 1 ? `Result ${i + 1}` : ""}
          />
        ))}
      </div>
    </aside>
  );
}
