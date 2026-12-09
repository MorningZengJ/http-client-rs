import { useEffect, useRef, useState, type ReactElement, type UIEvent } from "react";
import { IconBraces, IconTrash } from "@tabler/icons-react";
import { Modal, Stack, Text } from "@mantine/core";
import { useTranslation } from "react-i18next";
import { useVirtualizer } from "@tanstack/react-virtual";
import { api } from "../api";
import { useStore } from "../store";
import type { ScriptConsoleEntry } from "../consolePayload";
import { statusClass } from "../format";
import { formatFrame, isLocalFrame, traceSummaryText } from "../scriptDebug";
import { LIST_OVERSCAN, virtualRowStyle } from "../virtualList";
import { LogsView } from "./LogsView";
import type { RunErrorDto, ScriptFrame, ScriptGlobalsSnapshot, ScriptTrace } from "../types";

/** Scroll positions closer than this to the bottom count as "pinned";
 *  new entries only auto-scroll while pinned, so reading history is
 *  never interrupted. */
const PINNED_THRESHOLD = 48;

/** Console blocks are tall; virtualize once a few runs have piled up. */
const VIRTUALIZE_AFTER = 10;

/**
 * Script console tool window: entries accumulate for the app's
 * lifetime — one per run (a standalone preview, the buffered output of
 * a failed `.http` run, or a successful run's per-request output, IDEA
 * Run-window style) — and clear only via the toolbar button. Stack
 * frames jump to their source (same reveal mechanism as the history
 * jump); internal frames (`<eval>`, `eval_script`, URLs) are shown but
 * not clickable.
 */
export function ScriptConsole(): ReactElement {
  const { t } = useTranslation();
  const entries = useStore((s) => s.scriptConsole);
  const clear = useStore((s) => s.clearScriptConsole);
  const markRead = useStore((s) => s.markScriptConsoleRead);
  const [globalsOpen, setGlobalsOpen] = useState(false);
  const [globals, setGlobals] = useState<ScriptGlobalsSnapshot | null>(null);
  const scrollRef = useRef<HTMLDivElement | null>(null);
  // True while the viewport hugs the bottom; scroll events update it,
  // entry updates consume it (see the effect below).
  const pinned = useRef(true);
  const virtual = entries.length > VIRTUALIZE_AFTER;

  // Entries are variable-height blocks (error stacks, traces, log bodies),
  // so they are measured after mount rather than estimated once.
  const virtualizer = useVirtualizer({
    count: entries.length,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => 200,
    overscan: LIST_OVERSCAN,
    getItemKey: (index) => index,
  });

  // The panel only mounts while visible; rendering the entries is the
  // read that clears the stripe dot.
  useEffect(() => {
    markRead();
  }, [markRead]);

  // Follow new output while the user is at the bottom.
  useEffect(() => {
    if (!pinned.current) return;
    if (virtual) {
      if (entries.length > 0) virtualizer.scrollToIndex(entries.length - 1, { align: "end" });
      return;
    }
    const el = scrollRef.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [entries, virtual, virtualizer]);

  const onScroll = (event: UIEvent<HTMLDivElement>) => {
    const el = event.currentTarget;
    pinned.current = el.scrollHeight - el.scrollTop - el.clientHeight < PINNED_THRESHOLD;
  };

  return (
    <div className="script-console">
      <div className="panel-label-row">
        <div className="panel-actions">
          <button
            type="button"
            className="panel-btn"
            title={t("console.globals")}
            onClick={() => {
              setGlobalsOpen(true);
              setGlobals(null);
              void api
                .scriptGlobals()
                .then(setGlobals)
                .catch(() => setGlobals({ variables: {}, headers: [] }));
            }}
          >
            <IconBraces size={16} />
          </button>
          <button
            type="button"
            className="panel-btn"
            title={t("common.clearAll")}
            disabled={entries.length === 0}
            onClick={() => {
              pinned.current = true;
              clear();
            }}
          >
            <IconTrash size={16} />
          </button>
        </div>
      </div>
      <div className="script-console-scroll" ref={scrollRef} onScroll={onScroll}>
        {entries.length === 0 ? (
          <div className="resp-empty">{t("console.empty")}</div>
        ) : virtual ? (
          <div style={{ height: virtualizer.getTotalSize(), position: "relative" }}>
            {virtualizer.getVirtualItems().map((item) => (
              <div
                key={item.key}
                data-index={item.index}
                ref={virtualizer.measureElement}
                // Virtual rows lose the flex `gap`; keep the same spacing.
                style={{ ...virtualRowStyle(item), paddingBottom: 10 }}
              >
                <ConsoleEntryBlock entry={entries[item.index]} />
              </div>
            ))}
          </div>
        ) : (
          entries.map((entry, index) => <ConsoleEntryBlock key={index} entry={entry} />)
        )}
      </div>
      <Modal
        opened={globalsOpen}
        onClose={() => setGlobalsOpen(false)}
        title={t("console.globalsTitle")}
        closeButtonProps={{ "aria-label": t("common.close"), title: t("common.closeDialog") }}
        centered
        size="lg"
      >
        {globals === null ? (
          <Text size="sm" c="dimmed">
            {t("common.loading")}
          </Text>
        ) : (
          <Stack gap="md">
            <div>
              <div className="script-section-title">{t("console.globalsVariables")}</div>
              {Object.keys(globals.variables).length === 0 ? (
                <Text size="sm" c="dimmed">
                  {t("console.globalsEmpty")}
                </Text>
              ) : (
                <div className="globals-table">
                  {Object.entries(globals.variables).map(([name, value]) => (
                    <div className="globals-row" key={name}>
                      <code>{name}</code>
                      <span>{value}</span>
                    </div>
                  ))}
                </div>
              )}
            </div>
            <div>
              <div className="script-section-title">{t("console.globalsHeaders")}</div>
              {globals.headers.length === 0 ? (
                <Text size="sm" c="dimmed">
                  {t("console.globalsEmpty")}
                </Text>
              ) : (
                <div className="globals-table">
                  {globals.headers.map(([name, value], index) => (
                    <div className="globals-row" key={`${name}-${index}`}>
                      <code>{name}</code>
                      <span>{value}</span>
                    </div>
                  ))}
                </div>
              )}
            </div>
          </Stack>
        )}
      </Modal>
    </div>
  );
}

/** One run's payload: header (source, status chip, duration, time),
 *  then the error / execution timeline / console output sections. */
function ConsoleEntryBlock({ entry }: { entry: ScriptConsoleEntry }): ReactElement {
  const { t } = useTranslation();
  const time = new Date(entry.ranAt).toLocaleTimeString();
  const runs = entry.runs ?? [];
  return (
    <div className="script-entry">
      <div className="script-console-head">
        <span className="script-console-title" title={entry.title}>
          {entry.title}
        </span>
        <span className={`script-chip ${entry.error ? "script-chip-failed" : "script-chip-ok"}`}>
          {entry.error ? t("console.failed") : t("console.ok")}
        </span>
        {entry.durationMs != null && <span className="script-meta">{entry.durationMs}ms</span>}
        <span className="script-meta">{time}</span>
      </div>

      {runs.length > 0 ? (
        runs.map((run, index) => (
          <div className="script-run" key={`${run.label}-${index}`}>
            <div className="script-run-head">
              <span className="script-run-label" title={run.label}>
                {run.label}
              </span>
              <span className={`sum-status ${statusClass(run.status)}`}>{run.status}</span>
              {run.tests.length > 0 && (
                <span
                  className={
                    run.tests.every((test) => test.passed)
                      ? "script-test-count ok"
                      : "script-test-count failed"
                  }
                >
                  {t("console.testsCount", {
                    passed: run.tests.filter((test) => test.passed).length,
                    total: run.tests.length,
                  })}
                </span>
              )}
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
            {run.tests.length > 0 && (
              <div className="script-section">
                <div className="script-section-title">{t("console.tests")}</div>
                <div className="script-tests">
                  {run.tests.map((test, index) => (
                    <div
                      className={
                        test.passed
                          ? "script-test script-test-passed"
                          : "script-test script-test-failed"
                      }
                      key={`${test.name}-${index}`}
                    >
                      <span className="script-test-mark" aria-hidden>
                        {test.passed ? "✓" : "✕"}
                      </span>
                      <span className="script-test-name">{test.name}</span>
                      {test.message && <span className="script-test-message">{test.message}</span>}
                    </div>
                  ))}
                </div>
              </div>
            )}
          </div>
        ))
      ) : (
        <>
          {entry.error && <ErrorBlock error={entry.error} />}

          {entry.traces.length > 0 && (
            <div className="script-section">
              <div className="script-section-title">{t("console.timeline")}</div>
              <div className="script-traces">
                {entry.traces.map((trace, index) => (
                  <TraceRow key={index} trace={trace} />
                ))}
              </div>
            </div>
          )}

          <div className="script-section">
            {entry.traces.length > 0 && (
              <div className="script-section-title">{t("console.output")}</div>
            )}
            <LogsView logs={entry.logs} />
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
      {trace.elapsed_ms != null && <span className="trace-elapsed">{trace.elapsed_ms}ms</span>}
      {summary && <span className="trace-summary">{summary}</span>}
    </div>
  );
}

function shortName(path: string): string {
  const cut = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  return cut === -1 ? path : path.slice(cut + 1);
}
