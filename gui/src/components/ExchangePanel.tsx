import { type CSSProperties, type ReactNode } from "react";
import { RequestPanel } from "./RequestPanel";
import { ResponsePanel } from "./ResponsePanel";
import { useLayout } from "../layout";
import { startResize } from "../layoutDrag";

interface SectionProps {
  which: "request" | "response";
  collapsed: boolean;
  style: CSSProperties;
  children: ReactNode;
}

/**
 * One collapsible section of the merged Exchange window: a full-row
 * clickable header (▸/▾ + title) over the panel body. The header is a
 * plain button inside `.tool-content`, so it never enters the outer
 * tool-header's drag (startToolMove bails on nested buttons).
 * Collapsing hides `.sec-body` via CSS — the panel stays mounted and
 * keeps its scroll position / tab state.
 */
function Section({ which, collapsed, style, children }: SectionProps) {
  const toggleSection = useLayout((s) => s.toggleSection);
  const title = which === "request" ? "Request" : "Response";
  return (
    <section
      className={collapsed ? "exchange-sec collapsed" : "exchange-sec"}
      data-sec={which}
      style={style}
    >
      <button
        type="button"
        className="sec-header"
        aria-expanded={!collapsed}
        aria-label={`${title} section`}
        onClick={() => toggleSection(which)}
      >
        <span className="sec-chevron" aria-hidden>
          {collapsed ? "▸" : "▾"}
        </span>
        <span className="sec-title">{title}</span>
      </button>
      <div className="sec-body">{children}</div>
    </section>
  );
}

/**
 * The merged Request/Response tool window: Request on top, Response on
 * bottom, each collapsible via its section header, with a draggable
 * splitter between them while both are expanded. Collapse flags and the
 * split size are session-only layout-store fields.
 */
export function ExchangePanel() {
  const reqCollapsed = useLayout((s) => s.reqCollapsed);
  const respCollapsed = useLayout((s) => s.respCollapsed);
  const sectionSize = useLayout((s) => s.sectionSize);

  // Flex rules per collapse state (see plan table): collapsed sections
  // keep only their header (0 0 auto); expanded Request is content-sized
  // with a natural cap (or an explicit dragged px share), expanded
  // Response absorbs the slack.
  const reqStyle: CSSProperties = reqCollapsed
    ? { flex: "0 0 auto" }
    : respCollapsed
      ? { flex: "1 1 auto", minHeight: 0 }
      : sectionSize != null
        ? {
            flex: `0 0 ${sectionSize}px`,
            maxHeight: "calc(100% - 48px)",
            minHeight: 0,
          }
        : { flex: "0 1 auto", maxHeight: "45%", minHeight: 0 };
  const respStyle: CSSProperties = respCollapsed
    ? { flex: "0 0 auto" }
    : { flex: "1 1 auto", minHeight: 0 };

  return (
    <div className="exchange">
      <Section which="request" collapsed={reqCollapsed} style={reqStyle}>
        <RequestPanel />
      </Section>

      {!reqCollapsed && !respCollapsed && (
        <div
          className="split-h"
          data-split="section"
          role="separator"
          aria-orientation="horizontal"
          title="拖动调整请求/响应高度（双击复位）"
          onPointerDown={(e) => startResize("section", e)}
          onDoubleClick={() => useLayout.getState().clearSectionSize()}
        />
      )}

      <Section which="response" collapsed={respCollapsed} style={respStyle}>
        <ResponsePanel />
      </Section>
    </div>
  );
}
