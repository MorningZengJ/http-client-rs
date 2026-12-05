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

/**
 * Cross-file jump target for one inherited header: the winning
 * `.headers.*` file plus its raw value position (0-based). Unlocatable
 * positions fall back to the file top.
 */
export function inheritedHeaderJumpTarget(header: InheritedHeader): {
  path: string;
  line: number;
  column: number;
} {
  return {
    path: header.file,
    line: header.line ?? 0,
    column: header.column ?? 0,
  };
}

export interface InheritedHeaderZoneOptions {
  fontFamily: string;
  fontSize: number;
  lineHeight: number;
  /** i18n label appended to `override: true` rows. */
  overrideLabel: string;
  /** Accessible label and tooltip for one row's jump button. */
  jumpLabel: (header: InheritedHeader) => string;
  /** Called when a row's gutter jump button is activated. */
  onJump: (header: InheritedHeader) => void;
}

export interface InheritedHeaderZone {
  domNode: HTMLDivElement;
  /** Gutter node: one jump button per row, aligned with the content rows. */
  marginDomNode: HTMLDivElement;
  /** View-zone height in editor lines (one row per inherited header). */
  heightInLines: number;
}

/** Arrow-up-right glyph built without `innerHTML`. */
function createJumpIcon(): SVGSVGElement {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("fill", "none");
  svg.setAttribute("stroke", "currentColor");
  svg.setAttribute("stroke-width", "2");
  svg.setAttribute("stroke-linecap", "round");
  svg.setAttribute("stroke-linejoin", "round");
  svg.setAttribute("aria-hidden", "true");
  const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
  path.setAttribute("d", "M7 17 17 7M8 7h9v9");
  svg.appendChild(path);
  return svg;
}

/**
 * Build one request block's inherited-header preview: a non-interactive
 * content node rendered by Monaco inside a view zone, plus a gutter
 * (`marginDomNode`) carrying one jump button per row.
 *
 * The content node is not part of the document, adds no line numbers,
 * and neither mouse events nor keyboard focus can reach it. Only the
 * margin buttons are interactive; they stop mousedown/click propagation
 * so Monaco's editor-level handlers never see them.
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

  // Monaco appends this node to the gutter and manages its top/height.
  const marginDomNode = document.createElement("div");
  marginDomNode.className = "http-inherited-header-margin";
  marginDomNode.style.height = `${block.headers.length * options.lineHeight}px`;

  block.headers.forEach((header, index) => {
    // Defensive: a preview from an older backend (e.g. during a hot
    // reload) has no source file, so a button would be a dead control.
    if (!header.file) return;
    const button = document.createElement("button");
    button.type = "button";
    button.className = "http-inherited-header-jump";
    // The margin container is aria-hidden (Monaco); keep the button out
    // of the tab order instead of exposing a focusable hidden control.
    button.tabIndex = -1;
    const label = options.jumpLabel(header);
    button.title = label;
    button.setAttribute("aria-label", label);
    button.style.top = `${index * options.lineHeight}px`;
    button.style.height = `${options.lineHeight}px`;
    button.appendChild(createJumpIcon());
    button.addEventListener("mousedown", (event) => event.stopPropagation());
    button.addEventListener("click", (event) => {
      event.preventDefault();
      event.stopPropagation();
      options.onJump(header);
    });
    marginDomNode.appendChild(button);
  });

  return { domNode, marginDomNode, heightInLines: block.headers.length };
}
