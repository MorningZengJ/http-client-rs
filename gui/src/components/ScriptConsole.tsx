import { useEffect, type ReactElement } from "react";
import { useTranslation } from "react-i18next";
import { useStore } from "../store";
import { statusClass } from "../format";
import { formatFrame, isLocalFrame, traceSummaryText } from "../scriptDebug";
import { LogsView } from "./LogsView";
import type { RunErrorDto, ScriptFrame, ScriptTrace } from "../types";

/**
 * Script console tool window: a standalone preview run, the buffered
 * console lines / traces / error of a failed `.http` run, or the
 * per-request output of a successful one (one section per request,
 * IDEA Run-window style). Stack frames jump to their source (same
 * reveal mechanism as the history jump); internal frames (`<eval>`,
 * `eval_script`, URLs) are shown but not clickable.
 */
export function ScriptConsole(): ReactElement {
  const { t } = useTranslation();
  const payload = useStore((s) => s.scriptConsole);
  const markRead = useStore((s) => s.markScriptConsoleRead);

  // The panel only mounts while visible; rendering the payload is the
  // read that clears the stripe dot.
  useEffect(() => {
    markRead();
  }, [markRead]);

  if (!payload) {
    return (
      <div className="script-console">
        <div className="resp-empty">{t("console.empty")}</div>
      </div>
    );
  }

  const time = new Date(payload.ranAt).toLocaleTimeString();
  const runs = payload.runs ?? [];
  return (
    <div className="script-console">
      <div className="script-console-head">
        <span className="script-console-title" title={payload.title}>
          {payload.title}
        </span>
        <span
          className={`script-chip ${payload.error ? "script-chip-failed" : "script-chip-ok"}`}
        >
          {payload.error ? t("console.failed") : t("console.ok")}
        </span>
        {payload.durationMs != null && (
          <span className="script-meta">{payload.durationMs}ms</span>
        )}
        <span className="script-meta">{time}</span>
      </div>

      {runs.length > 0 ? (
        runs.map((run, index) => (
          <div className="script-run" key={`${run.label}-${index}`}>
            <div className="script-run-head">
              <span className="script-run-label" title={run.label}>
                {run.label}
              </span>
              <span className={`sum-status ${statusClass(run.status)}`}>
                {run.status}
              </span>
            </div>
            {run.traces.length > 0 && (
              <div className="script-section">
                <div className="script-section-title">{t("console.timeline")}</div>
                <div className="script-traces">
                  {run.traces.map((trace, index) => (
                    <TraceRow key={index} trace={trace} />
                  ))}
                </div>
              </div>
            )}
            {run.logs.length > 0 && (
              <div className="script-section">
                {run.traces.length > 0 && (
                  <div className="script-section-title">{t("console.output")}</div>
                )}
                <LogsView logs={run.logs} />
              </div>
            )}
          </div>
        ))
      ) : (
        <>
          {payload.error && <ErrorBlock error={payload.error} />}

          {payload.traces.length > 0 && (
            <div className="script-section">
              <div className="script-section-title">{t("console.timeline")}</div>
              <div className="script-traces">
                {payload.traces.map((trace, index) => (
                  <TraceRow key={index} trace={trace} />
                ))}
              </div>
            </div>
          )}

          <div className="script-section">
            {payload.traces.length > 0 && (
              <div className="script-section-title">{t("console.output")}</div>
            )}
            <LogsView logs={payload.logs} />
          </div>
        </>
      )}
    </div>
  );
}

/** Error message plus the parsed stack; local frames are clickable. */
function ErrorBlock({ error }: { error: RunErrorDto }): ReactElement {
  const head =
    error.kind === "interceptor" && error.file
      ? `interceptor ${error.file} failed: ${error.message}`
      : error.message;
  return (
    <div className="script-error">
      <div className="script-error-msg">{head}</div>
      {error.stack.length > 0 && (
        <div className="script-error-frames">
          {error.stack.map((frame, index) => (
            <FrameRow key={index} frame={frame} />
          ))}
        </div>
      )}
    </div>
  );
}

function FrameRow({ frame }: { frame: ScriptFrame }): ReactElement {
  const { t } = useTranslation();
  const label = formatFrame(frame).trimStart();
  if (!isLocalFrame(frame)) {
    return <div className="script-frame script-frame-internal">{label}</div>;
  }
  return (
    <button
      type="button"
      className="script-frame script-frame-link"
      title={t("console.jumpToFrame")}
      onClick={() => void jumpToFrame(frame)}
    >
      {label}
    </button>
  );
}

/** Reveal the frame's source — same mechanism as the history jump. */
async function jumpToFrame(frame: ScriptFrame): Promise<void> {
  const store = useStore.getState();
  store.setPendingReveal({
    path: frame.file,
    line: Math.max(frame.line - 1, 0),
    column: Math.max(frame.column - 1, 0),
  });
  await store.openPath(frame.file);
  // Drop a stale reveal when the file never opened (openPath reports
  // failures through the notification panel instead of throwing).
  if (!useStore.getState().tabs.some((tab) => tab.path === frame.file)) {
    useStore.getState().setPendingReveal(null);
  }
}

function TraceRow({ trace }: { trace: ScriptTrace }): ReactElement {
  const { t } = useTranslation();
  const fileName = trace.file ? shortName(trace.file) : null;
  const summary = trace.summary ? traceSummaryText(trace.summary) : null;
  // Explicit map keeps the strictly-typed i18next keys checked.
  const statusKey = {
    ok: "console.status.ok",
    error: "console.status.error",
    timeout: "console.status.timeout",
  } as const;
  return (
    <div className={`script-trace script-trace-${trace.status}`}>
      <span className="trace-status">{t(statusKey[trace.status])}</span>
      <span className="trace-phase">{trace.phase}</span>
      {fileName && <span className="trace-file">{fileName}</span>}
      {trace.elapsed_ms != null && (
        <span className="trace-elapsed">{trace.elapsed_ms}ms</span>
      )}
      {summary && <span className="trace-summary">{summary}</span>}
    </div>
  );
}

function shortName(path: string): string {
  const cut = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  return cut === -1 ? path : path.slice(cut + 1);
}
