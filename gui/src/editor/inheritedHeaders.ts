import type { InheritedHeader, InheritedHeadersBlock } from "../types";

/** One display row of the inherited-header ghost block. */
export interface InheritedHeaderRow {
  /** `Name: value`, or `Name:` for an empty value. */
  text: string;
  /** The winning rule replaces the request's own same-named header. */
  override: boolean;
}

/** Convert inherited headers into display rows (pure; no DOM). */
export function inheritedHeaderRows(headers: InheritedHeader[]): InheritedHeaderRow[] {
  return headers.map((header) => ({
    text: header.value === "" ? `${header.name}:` : `${header.name}: ${header.value}`,
    override: header.force_override,
  }));
}

export interface InheritedHeaderZoneOptions {
  fontFamily: string;
  fontSize: number;
  lineHeight: number;
  /** i18n label appended to `override: true` rows. */
  overrideLabel: string;
}

export interface InheritedHeaderZone {
  domNode: HTMLDivElement;
  /** View-zone height in editor lines (one row per inherited header). */
  heightInLines: number;
}

/**
 * Build the non-interactive DOM for one request block's inherited
 * headers. The node is rendered by Monaco inside a view zone: it is not
 * part of the document, adds no line numbers, and neither mouse events
 * nor keyboard focus can reach it.
 *
 * Values come from user-editable `.headers.*` files, so build every row
 * with `textContent` (never `innerHTML`).
 */
export function buildInheritedHeaderZone(
  block: InheritedHeadersBlock,
  options: InheritedHeaderZoneOptions,
): InheritedHeaderZone {
  const domNode = document.createElement("div");
  domNode.className = "http-inherited-headers";
  domNode.setAttribute("aria-hidden", "true");
  domNode.tabIndex = -1;
  domNode.style.fontFamily = options.fontFamily;
  domNode.style.fontSize = `${options.fontSize}px`;
  domNode.style.lineHeight = `${options.lineHeight}px`;
  domNode.style.pointerEvents = "none";
  domNode.style.userSelect = "none";

  for (const row of inheritedHeaderRows(block.headers)) {
    const line = document.createElement("div");
    line.className = "http-inherited-header-row";
    if (row.override) line.classList.add("is-override");

    const text = document.createElement("span");
    text.className = "http-inherited-header-text";
    text.textContent = row.text;
    line.appendChild(text);

    if (row.override) {
      const badge = document.createElement("span");
      badge.className = "http-inherited-header-override";
      badge.textContent = options.overrideLabel;
      line.appendChild(badge);
    }
    domNode.appendChild(line);
  }

  return { domNode, heightInLines: block.headers.length };
}
