import { useEffect, useMemo, useState, type MouseEvent } from "react";
import { IconCheck, IconCopy } from "@tabler/icons-react";
import { useTranslation } from "react-i18next";
import { basename } from "../path";
import { useCopyFeedback } from "./ExchangeParts";
import {
  analyzeLogMessage,
  MAX_FORMAT_CHARS,
  type LogAnalysis,
  type LogLanguage,
} from "../logFormat";
import { colorizeLogText } from "../editor/logColorize";
import type { ScriptLog } from "../types";

const KIND_LABEL: Record<Exclude<LogAnalysis["kind"], "text">, string> = {
  json: "JSON",
  ndjson: "NDJSON",
  xml: "XML",
  html: "HTML",
  form: "FORM",
  image: "IMG",
};

/**
 * Interceptor `console.*` output, rendered by detected content type:
 * JSON/NDJSON pretty-printed and highlighted with Body's tokenizer,
 * XML/HTML highlighted, form bodies as decoded key/value rows, and
 * base64 image data URIs as previews. Every typed entry can switch
 * back to the exact original message.
 */
export function LogsView({ logs }: { logs: ScriptLog[] }) {
  const { t } = useTranslation();
  if (logs.length === 0) {
    return <div className="resp-empty">{t("logs.empty")}</div>;
  }
  return (
    <div className="logs-list">
      {logs.map((entry, index) => (
        <LogEntry key={index} entry={entry} />
      ))}
    </div>
  );
}

function LogEntry({ entry }: { entry: ScriptLog }) {
  const { t } = useTranslation();
  const analysis = useMemo(
    () => analyzeLogMessage(entry.message),
    [entry.message],
  );
  const [showFormatted, setShowFormatted] = useState(true);
  const [expanded, setExpanded] = useState(true);
  const { copiedKey, copy } = useCopyFeedback();
  // Text and oversized messages have no alternate representation, so
  // they always show the raw message (no no-op toggle).
  const showTyped = showFormatted && analysis.canToggle;

  const toggleExpanded = () => setExpanded((value) => !value);

  // Clicking the header row toggles; inner buttons (格式化/原文、复制)
  // keep their own action, and a drag-select must not collapse.
  const onHeadClick = (event: MouseEvent<HTMLDivElement>) => {
    if ((event.target as HTMLElement).closest("button")) return;
    const selection = window.getSelection();
    if (selection && !selection.isCollapsed) return;
    toggleExpanded();
  };

  return (
    <div
      className={`log-entry log-${entry.level}${expanded ? "" : " collapsed"}`}
    >
      <div className="log-head" onClick={onHeadClick}>
        <button
          type="button"
          className="log-chevron"
          aria-expanded={expanded}
          aria-label={
            expanded ? t("logs.collapseAria") : t("logs.expandAria")
          }
          title={expanded ? t("common.collapse") : t("common.expand")}
          onClick={toggleExpanded}
        >
          {expanded ? "▾" : "▸"}
        </button>
        <span className="log-level">{entry.level}</span>
        {entry.file && (
          <span className="log-origin" title={entry.file}>
            {basename(entry.file)}
            {entry.phase ? ` · ${entry.phase}` : ""}
          </span>
        )}
        {analysis.kind !== "text" && (
          <span className="log-kind">{KIND_LABEL[analysis.kind]}</span>
        )}
        <span className="toolbar-spacer" />
        {analysis.canToggle && (
          <div
            className="body-seg"
            role="group"
            aria-label={t("logs.formatAria")}
          >
            <button
              type="button"
              className={showFormatted ? "on" : ""}
              aria-pressed={showFormatted}
              onClick={() => setShowFormatted(true)}
            >
              {t("common.format")}
            </button>
            <button
              type="button"
              className={!showFormatted ? "on" : ""}
              aria-pressed={!showFormatted}
              onClick={() => setShowFormatted(false)}
            >
              {t("common.raw")}
            </button>
          </div>
        )}
        <button
          type="button"
          className={copiedKey === "log" ? "sec-btn copied" : "sec-btn"}
          title={copiedKey === "log" ? t("common.copied") : t("logs.copyRaw")}
          aria-label={t("logs.copyRaw")}
          onClick={() => void copy(entry.message, "log")}
        >
          {copiedKey === "log" ? (
            <IconCheck size={13} />
          ) : (
            <IconCopy size={13} />
          )}
        </button>
      </div>

      <div className="log-body">
        {showTyped && analysis.prefix !== "" && (
          <div className="log-prefix" title={analysis.prefix}>
            {analysis.prefix}
          </div>
        )}

        {analysis.tooLarge ? (
          <>
            <div className="log-note">
              {t("logs.tooLarge", { kb: Math.round(MAX_FORMAT_CHARS / 1024) })}
            </div>
            <RawText text={entry.message} />
          </>
        ) : !showTyped ? (
          <RawText text={entry.message} />
        ) : analysis.kind === "form" && analysis.pairs ? (
          <FormRows pairs={analysis.pairs} />
        ) : analysis.kind === "image" && analysis.imageSrc ? (
          <ImagePreview src={analysis.imageSrc} />
        ) : analysis.formatted !== "" && analysis.language ? (
          <HighlightedCode
            text={analysis.formatted}
            language={analysis.language}
          />
        ) : (
          <RawText text={entry.message} />
        )}
      </div>
    </div>
  );
}

function RawText({ text }: { text: string }) {
  return <pre className="log-raw">{text}</pre>;
}

interface HighlightedCodeProps {
  text: string;
  language: LogLanguage;
}

/**
 * Read-only colorized block: gutter + Monaco-colorized HTML. No editor
 * instance is created, so a fully expanded log list stays cheap.
 */
function HighlightedCode({ text, language }: HighlightedCodeProps) {
  const key = `${language}\u0000${text}`;
  const [rendered, setRendered] = useState<{
    key: string;
    html: string;
  } | null>(null);

  useEffect(() => {
    let cancelled = false;
    void (async () => {
      try {
        const html = await colorizeLogText(text, language);
        if (!cancelled) {
          setRendered({ key, html: stripTrailingBreak(html) });
        }
      } catch {
        if (!cancelled) setRendered(null);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [key, text, language]);

  // Only the result for the current text may paint; a stale promise
  // from a previous run must not replace the fallback (StrictMode).
  const html = rendered?.key === key ? rendered.html : null;
  const gutter = useMemo(() => {
    const lines = text.split(/\r\n|\r|\n/).length;
    return Array.from({ length: lines }, (_, index) => String(index + 1)).join(
      "\n",
    );
  }, [text]);

  return (
    <div className="log-scroll">
      <div className="log-scroll-inner">
        <pre className="log-gutter" aria-hidden="true">
          {gutter}
        </pre>
        <pre className="log-code">
          {html ? (
            // Safe: Monaco's colorizer HTML-escapes the message text and
            // emits only fixed <span class="mtkN"> / <br/> markup.
            <span dangerouslySetInnerHTML={{ __html: html }} />
          ) : (
            text
          )}
        </pre>
      </div>
    </div>
  );
}

/** colorize appends one <br/> per line; drop the one after the last line. */
function stripTrailingBreak(html: string): string {
  return html.endsWith("<br/>") ? html.slice(0, -"<br/>".length) : html;
}

function FormRows({ pairs }: { pairs: [string, string][] }) {
  const { t } = useTranslation();
  return (
    <div className="log-scroll">
      <div className="log-form">
        {pairs.map(([key, value], index) => (
          <div className="log-form-row" key={`${key}-${index}`}>
            <span className="log-form-key">{key}</span>
            <span className="log-form-value">
              {value === "" ? (
                <span className="log-form-empty">{t("logs.emptyValue")}</span>
              ) : (
                value
              )}
            </span>
          </div>
        ))}
      </div>
    </div>
  );
}

function ImagePreview({ src }: { src: string }) {
  const { t } = useTranslation();
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    setFailed(false);
  }, [src]);

  if (failed) {
    return <div className="log-note">{t("logs.imageDecodeFailed")}</div>;
  }
  return (
    <div className="log-image">
      <img
        src={src}
        alt={t("logs.imageAlt")}
        loading="lazy"
        decoding="async"
        onError={() => setFailed(true)}
      />
    </div>
  );
}
