import { lazy, Suspense, useEffect, useMemo, useState, type ReactNode } from "react";
import { IconCheck, IconCopy } from "@tabler/icons-react";
import { useTranslation } from "react-i18next";
import { copyText } from "../clipboard";
import { isSensitiveHeader } from "../mask";
import { tryPrettyJson } from "../format";

// The body viewer mounts Monaco; keep it in the editor chunk so the
// inspectors' shell does not pull the editor runtime at startup.
const BodyViewer = lazy(() =>
  import("./BodyViewer").then((module) => ({ default: module.BodyViewer })),
);

/**
 * Shared building blocks for the Request/Response inspectors:
 * tab row, per-tab pane (mounted once so scroll position survives
 * tab switches), key-value header table and the body viewer shell.
 */

/** Copy button feedback: shows a check for ~1.4s after a successful copy. */
export function useCopyFeedback(): {
  copiedKey: string | null;
  copy: (text: string, key: string) => Promise<boolean>;
} {
  const [copiedKey, setCopiedKey] = useState<string | null>(null);
  useEffect(() => {
    if (copiedKey == null) return;
    const timer = window.setTimeout(() => setCopiedKey(null), 1400);
    return () => window.clearTimeout(timer);
  }, [copiedKey]);

  const copy = async (text: string, key: string) => {
    const ok = await copyText(text);
    if (ok) setCopiedKey(key);
    return ok;
  };
  return { copiedKey, copy };
}

export interface TabDef<V extends string> {
  value: V;
  label: string;
}

interface TabRowProps<V extends string> {
  tabs: TabDef<V>[];
  value: V;
  onChange: (value: V) => void;
  label: string;
}

/** `.resp-tab` row shared by both inspectors (active = lamp underline). */
export function TabRow<V extends string>({ tabs, value, onChange, label }: TabRowProps<V>) {
  return (
    <div className="resp-tabs" role="tablist" aria-label={label}>
      {tabs.map((tab) => (
        <button
          key={tab.value}
          type="button"
          role="tab"
          aria-selected={value === tab.value}
          className={value === tab.value ? "resp-tab active" : "resp-tab"}
          onClick={() => onChange(tab.value)}
        >
          {tab.label}
        </button>
      ))}
    </div>
  );
}

interface PaneProps {
  active: boolean;
  children: ReactNode;
}

/**
 * One tab's content: rendered from its first activation, then kept
 * mounted (hidden via `visibility`) so scroll position and the Monaco
 * instance survive tab switches without re-creating anything.
 */
export function Pane({ active, children }: PaneProps) {
  const [everActive, setEverActive] = useState(active);
  useEffect(() => {
    if (active) setEverActive(true);
  }, [active]);

  return (
    <div className={active ? "resp-pane active" : "resp-pane"} aria-hidden={!active}>
      {everActive ? children : null}
    </div>
  );
}

interface HeaderTableProps {
  headers: [string, string][];
  emptyText: string;
  /** false = show raw values (Cookies tab); true = mask sensitive ones. */
  mask?: boolean;
}

/**
 * Compact key-value header rows: name column, horizontally scrolling
 * value, sticky per-row copy (copies the real value even when masked).
 */
export function HeaderTable({ headers, emptyText, mask = true }: HeaderTableProps) {
  const { t } = useTranslation();
  const { copiedKey, copy } = useCopyFeedback();

  if (headers.length === 0) {
    return <div className="resp-empty">{emptyText}</div>;
  }

  return (
    <div className="headers-list" role="table">
      {headers.map(([name, value], index) => {
        const key = `${name}-${index}`;
        const sensitive = mask && isSensitiveHeader(name);
        const shown = sensitive ? "********" : value;
        return (
          <div key={key} className="header-line" role="row">
            <span className="h-name" role="cell">
              {name}:
            </span>
            <span className="h-value" role="cell" title={sensitive ? t("exchange.masked") : value}>
              {shown}
            </span>
            <button
              type="button"
              className={copiedKey === key ? "h-copy copied" : "h-copy"}
              title={copiedKey === key ? t("common.copied") : t("common.copy")}
              aria-label={t("exchange.copyHeader", { name })}
              onClick={() => void copy(value, key)}
            >
              {copiedKey === key ? <IconCheck size={13} /> : <IconCopy size={13} />}
            </button>
          </div>
        );
      })}
    </div>
  );
}

interface BodyViewProps {
  /** Body exactly as received (caller decodes bytes → text). */
  raw: string;
}

/**
 * Body pane: pretty/raw toggle (JSON only) + copy over the read-only
 * Monaco viewer. Non-JSON bodies show a single plain view.
 */
export function BodyView({ raw }: BodyViewProps) {
  const { t } = useTranslation();
  const { pretty, ok } = useMemo(() => tryPrettyJson(raw), [raw]);
  const [showPretty, setShowPretty] = useState(true);
  const { copiedKey, copy } = useCopyFeedback();
  const text = ok && showPretty ? pretty : raw;

  return (
    <div className="body-view">
      <div className="body-tools">
        {ok && (
          <div className="body-seg" role="group" aria-label={t("exchange.bodyFormatAria")}>
            <button
              type="button"
              className={showPretty ? "on" : ""}
              aria-pressed={showPretty}
              onClick={() => setShowPretty(true)}
            >
              {t("common.format")}
            </button>
            <button
              type="button"
              className={!showPretty ? "on" : ""}
              aria-pressed={!showPretty}
              onClick={() => setShowPretty(false)}
            >
              {t("common.raw")}
            </button>
          </div>
        )}
        <span className="toolbar-spacer" />
        <button
          type="button"
          className={copiedKey === "body" ? "sec-btn copied" : "sec-btn"}
          title={copiedKey === "body" ? t("common.copied") : t("exchange.copyBody")}
          aria-label={t("exchange.copyBody")}
          onClick={() => void copy(text, "body")}
        >
          {copiedKey === "body" ? <IconCheck size={14} /> : <IconCopy size={14} />}
        </button>
      </div>
      <div className="body-pane">
        <Suspense fallback={<pre className="log-raw">{text}</pre>}>
          <BodyViewer text={text} />
        </Suspense>
      </div>
    </div>
  );
}

/**
 * `Cookie: a=b; c=d` → [[a, b], [c, d]] for the request Cookies tab.
 * Empty list when the request carries no Cookie header.
 */
export function parseCookieHeader(headers: [string, string][]): [string, string][] {
  const cookie = headers.find(([name]) => name.toLowerCase() === "cookie");
  if (!cookie) return [];
  return cookie[1]
    .split(";")
    .map((pair) => pair.trim())
    .filter(Boolean)
    .map((pair) => {
      const eq = pair.indexOf("=");
      return eq >= 0 ? [pair.slice(0, eq).trim(), pair.slice(eq + 1).trim()] : [pair, ""];
    });
}
