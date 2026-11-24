import type { ReactNode } from "react";

/**
 * Shared Premium Dark field styling. The `st-*` classes carry the
 * whole look (height, fill, border, focus) through Mantine's classNames
 * API — no `.mantine-*` selectors, one place to maintain.
 */
export const stField = {
  classNames: { input: "st-input", label: "st-label", description: "st-desc" },
} as const;

export const stTextarea = {
  classNames: { textarea: "st-textarea", label: "st-label", description: "st-desc" },
} as const;

/** Mono eyebrow → title → one-line purpose → hairline. */
export function PanelHead({
  eyebrow,
  title,
  desc,
}: {
  eyebrow: string;
  title: string;
  desc: string;
}) {
  return (
    <header className="settings-panel-head">
      <span className="settings-eyebrow">{eyebrow}</span>
      <div className="settings-panel-title">{title}</div>
      <p className="settings-desc">{desc}</p>
    </header>
  );
}

/** A settings group card (slightly lifted surface, hairline border). */
export function GroupCard({
  title,
  hint,
  children,
}: {
  title: string;
  hint?: string;
  children: ReactNode;
}) {
  return (
    <section className="settings-group">
      <div className="settings-group-title">{title}</div>
      {hint ? <p className="settings-group-hint">{hint}</p> : null}
      {children}
    </section>
  );
}

/** Hairline separator between fields inside a group card. */
export function SettingsDivider() {
  return <div className="st-divider" role="separator" />;
}
