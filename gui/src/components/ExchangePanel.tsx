import { type CSSProperties, type ReactNode } from "react";
import { IconCheck, IconCopy } from "@tabler/icons-react";
import { useTranslation } from "react-i18next";
import { Hint } from "./Hint";
import { RequestPanel } from "./RequestPanel";
import { ResponsePanel } from "./ResponsePanel";
import { ExecutionSummary } from "./ExecutionSummary";
import { useCopyFeedback } from "./ExchangeParts";
import { useStore } from "../store";
import { useLayout } from "../layout";
import { startResize } from "../layoutDrag";
import { formatBytes } from "../format";
import { responseView } from "../responseView";

function bodySize(body: string | null): number {
  if (body == null) return 0;
  return new TextEncoder().encode(body).length;
}

/** Compact chip text for a serde `Duration` (`600s`, `100ms`, `2m`). */
function formatDurationValue(
  duration: { secs: number; nanos: number } | null | undefined,
): string | null {
  if (!duration) return null;
  const ms = duration.secs * 1000 + Math.floor(duration.nanos / 1_000_000);
  if (ms === 0) return "0ms";
  if (ms % 60_000 === 0) return `${ms / 60_000}m`;
  if (ms % 1000 === 0) return `${ms / 1000}s`;
  return `${ms}ms`;
}

interface SectionProps {
  which: "request" | "response";
  collapsed: boolean;
  style: CSSProperties;
  /** Right-of-title content inside the toggle button (badges, url…). */
  meta?: ReactNode;
  /** Buttons pinned at the row's right edge (outside the button). */
  actions?: ReactNode;
  children: ReactNode;
}

/**
 * One collapsible section of the merged Exchange window: a
 * `.sec-bar` row = full-width toggle button (chevron + title + meta)
 * plus sibling action buttons, over the panel body. The bar sits
 * directly in `.tool-content`, so it never enters the outer
 * tool-header's drag (startToolMove bails on nested buttons).
 * Collapsing hides `.sec-body` via CSS — the panel stays mounted and
 * keeps its scroll position / tab state.
 */
function Section({ which, collapsed, style, meta, actions, children }: SectionProps) {
  const { t } = useTranslation();
  const toggleSection = useLayout((s) => s.toggleSection);
  const title = which === "request" ? t("exchange.request") : t("exchange.response");
  return (
    <section
      className={collapsed ? "exchange-sec collapsed" : "exchange-sec"}
      data-sec={which}
      style={style}
    >
      <div className="sec-bar">
        <Hint label={t("exchange.sectionToggle", { title })}>
          <button
            type="button"
            className="sec-header"
            aria-expanded={!collapsed}
            aria-label={t("exchange.sectionAria", { title })}
            onClick={() => {
              // A drag-select over the URL must copy, not collapse.
              const selection = window.getSelection();
              if (selection && !selection.isCollapsed) return;
              toggleSection(which);
            }}
          >
            <span className="sec-chevron" aria-hidden>
              {collapsed ? "▸" : "▾"}
            </span>
            <span className="sec-title">{title}</span>
            {meta && <span className="sec-meta">{meta}</span>}
          </button>
        </Hint>
        {actions && <div className="sec-actions">{actions}</div>}
      </div>
      <div className="sec-body">{children}</div>
    </section>
  );
}

/**
 * The merged Request/Response tool window: one-line execution
 * summary, then Request on top / Response on bottom — each an
 * independently collapsible IDE section with its own tab row.
 * Collapse flags and the split size are session-only layout-store
 * fields.
 */
export function ExchangePanel() {
  const { t } = useTranslation();
  const entry = useStore((s) => s.history.find((h) => h.id === s.selectedHistoryId)) ?? null;
  const reqCollapsed = useLayout((s) => s.reqCollapsed);
  const respCollapsed = useLayout((s) => s.respCollapsed);
  const sectionSize = useLayout((s) => s.sectionSize);
  const { copiedKey, copy } = useCopyFeedback();

  // Flex rules per collapse state: collapsed sections keep only their
  // header (0 0 auto); expanded Request takes a fixed 45% share (its
  // panes are absolutely positioned, so there is no content height to
  // size from — the dragged px share overrides via sectionSize),
  // expanded Response absorbs the slack. The px-share cap reserves
  // room for the summary bar (30) + response bar (28) + splitter (7).
  const reqStyle: CSSProperties = reqCollapsed
    ? { flex: "0 0 auto" }
    : respCollapsed
      ? { flex: "1 1 auto", minHeight: 0 }
      : sectionSize != null
        ? {
            flex: `0 0 ${sectionSize}px`,
            maxHeight: "calc(100% - 66px)",
            minHeight: 0,
          }
        : { flex: "0 0 45%", minHeight: 0 };
  const respStyle: CSSProperties = respCollapsed
    ? { flex: "0 0 auto" }
    : { flex: "1 1 auto", minHeight: 0 };

  const request = entry?.result.request ?? null;
  const response = entry?.result.response ?? null;
  const prettyBody = response != null ? responseView(response).pretty : "";

  const requestInfo = request
    ? [
        t("exchange.requestInfo", {
          bytes: formatBytes(bodySize(request.body)),
          count: request.headers.length,
        }),
        request.flags.no_redirect && "no-redirect",
        request.flags.no_cookie_jar && "no-cookie-jar",
        request.flags.no_auto_encoding && "no-auto-encoding",
        request.flags.no_log && "no-log",
        request.version,
        request.timeout && `timeout ${formatDurationValue(request.timeout)}`,
        request.connection_timeout &&
          `connection-timeout ${formatDurationValue(request.connection_timeout)}`,
        request.proxy?.kind === "direct" && "proxy direct",
        request.proxy?.kind === "manual" && `proxy ${request.proxy.url}`,
        entry?.result.selected_environment &&
          t("exchange.requestEnv", {
            name: entry.result.selected_environment,
          }),
      ]
        .filter((part): part is string => Boolean(part))
        .join(" · ")
    : "";

  return (
    <div className="exchange">
      <ExecutionSummary entry={entry} />

      <Section
        which="request"
        collapsed={reqCollapsed}
        style={reqStyle}
        meta={
          request && (
            <>
              {request.name && (
                <span className="sec-name" title={request.name}>
                  {request.name}
                </span>
              )}
              <span className={`sec-method method-${request.method}`}>{request.method}</span>
              <span className="sec-url" title={request.url}>
                {request.url}
              </span>
              <span className="sec-info" title={requestInfo}>
                {requestInfo}
              </span>
            </>
          )
        }
        actions={
          request && (
            <button
              type="button"
              className={copiedKey === "req-url" ? "sec-btn copied" : "sec-btn"}
              title={copiedKey === "req-url" ? t("common.copied") : t("exchange.copyRequestUrl")}
              aria-label={t("exchange.copyRequestUrl")}
              onClick={() => void copy(request.url, "req-url")}
            >
              {copiedKey === "req-url" ? <IconCheck size={14} /> : <IconCopy size={14} />}
            </button>
          )
        }
      >
        <RequestPanel />
      </Section>

      {!reqCollapsed && !respCollapsed && (
        <div
          className="split-h"
          data-split="section"
          role="separator"
          aria-orientation="horizontal"
          title={t("exchange.sectionSplitter")}
          onPointerDown={(e) => startResize("section", e)}
          onDoubleClick={() => useLayout.getState().clearSectionSize()}
        />
      )}

      <Section
        which="response"
        collapsed={respCollapsed}
        style={respStyle}
        meta={
          response && (
            <>
              {request && response.url !== request.url && (
                <span className="sec-url" title={response.url}>
                  {response.url}
                </span>
              )}
              <span className="sec-info">{formatBytes(response.body.length)}</span>
            </>
          )
        }
        actions={
          response && (
            <button
              type="button"
              className={copiedKey === "resp-body" ? "sec-btn copied" : "sec-btn"}
              title={
                copiedKey === "resp-body" ? t("common.copied") : t("exchange.copyResponseBody")
              }
              aria-label={t("exchange.copyResponseBody")}
              onClick={() => void copy(prettyBody, "resp-body")}
            >
              {copiedKey === "resp-body" ? <IconCheck size={14} /> : <IconCopy size={14} />}
            </button>
          )
        }
      >
        <ResponsePanel />
      </Section>
    </div>
  );
}
