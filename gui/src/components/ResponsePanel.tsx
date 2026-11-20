import { useState } from "react";
import { Collapse } from "@mantine/core";
import { useStore } from "../store";
import type { ExecResponse, RunResult } from "../types";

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

function bodySize(body: number[]): string {
  const bytes = body.length;
  if (bytes < 1024) return `${bytes} B`;
  return `${(bytes / 1024).toFixed(1)} KB`;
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
        <span>{bodySize(response.body)}</span>
        <span className="sep">·</span>
        <span>{response.headers.length} headers</span>
      </div>
      <span className="url" title={response.url}>
        {response.url}
      </span>
    </div>
  );
}

function ResultBlock({ result, label }: { result: RunResult; label: string }) {
  const [headersOpen, setHeadersOpen] = useState(false);
  const { response, saved } = result;

  return (
    <>
      {label && <div className="panel-label">{label}</div>}
      <Readout response={response} />

      <div className="resp-section">
        <button
          type="button"
          className="resp-toggle"
          onClick={() => setHeadersOpen((v) => !v)}
        >
          {headersOpen ? "▾ Headers" : "▸ Headers"}
        </button>
        <Collapse expanded={headersOpen}>
          <div className="headers-list">
            {response.headers.map(([name, value]) => (
              <div key={name} className="header-line">
                <span className="h-name">{name}:</span>
                <span className="h-value">{value}</span>
              </div>
            ))}
          </div>
        </Collapse>
      </div>

      <div className="resp-section">
        <div className="resp-toggle" style={{ cursor: "default" }}>
          Body
        </div>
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
            <>
              kept (exists) {file.path}
            </>
          )}
        </div>
      ))}
    </>
  );
}

export function ResponsePanel() {
  const results = useStore((s) => s.results);
  const running = useStore((s) => s.running);

  return (
    <aside className="response-rail">
      <div className="panel-label">Response</div>
      <div className="response-scroll">
        {running && (
          <div className="resp-empty">
            Sending request<span className="k">…</span>
          </div>
        )}

        {!running && results.length === 0 && (
          <div className="resp-empty">
            Run a request to see its <span className="k">status</span>, timing
            and body here.
          </div>
        )}

        {results.map((result, i) => (
          <ResultBlock
            key={i}
            result={result}
            label={results.length > 1 ? `Result ${i + 1}` : ""}
          />
        ))}
      </div>
    </aside>
  );
}
