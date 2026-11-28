import {
  IconCode,
  IconDownload,
  IconFolder,
  IconKeyboard,
  IconLayoutGrid,
  IconPalette,
  IconShare,
  IconShieldCheck,
} from "@tabler/icons-react";

/**
 * The single source of truth for settings categories: nav label,
 * mono eyebrow (settings.toml truth), one-line purpose, and the
 * sidebar's line icon (Tabler — Mantine's official icon set).
 */
export type CategoryId =
  | "general"
  | "appearance"
  | "editor"
  | "proxy"
  | "security"
  | "workspace"
  | "updates"
  | "shortcuts";

export interface CategoryMeta {
  id: CategoryId;
  /** Translation key for the nav label + panel title. */
  labelKey: `settings.categories.${CategoryId}.label`;
  /** Mono English eyebrow above the title. */
  eyebrow: string;
  /** Translation key for the one-line purpose under the title. */
  descKey: `settings.categories.${CategoryId}.desc`;
  icon: typeof IconCode;
}

export const CATEGORIES = [
  {
    id: "general",
    labelKey: "settings.categories.general.label",
    eyebrow: "GENERAL",
    descKey: "settings.categories.general.desc",
    icon: IconLayoutGrid,
  },
  {
    id: "appearance",
    labelKey: "settings.categories.appearance.label",
    eyebrow: "APPEARANCE",
    descKey: "settings.categories.appearance.desc",
    icon: IconPalette,
  },
  {
    id: "editor",
    labelKey: "settings.categories.editor.label",
    eyebrow: "EDITOR",
    descKey: "settings.categories.editor.desc",
    icon: IconCode,
  },
  {
    id: "proxy",
    labelKey: "settings.categories.proxy.label",
    eyebrow: "PROXY",
    descKey: "settings.categories.proxy.desc",
    icon: IconShare,
  },
  {
    id: "security",
    labelKey: "settings.categories.security.label",
    eyebrow: "SECURITY",
    descKey: "settings.categories.security.desc",
    icon: IconShieldCheck,
  },
  {
    id: "workspace",
    labelKey: "settings.categories.workspace.label",
    eyebrow: "WORKSPACE",
    descKey: "settings.categories.workspace.desc",
    icon: IconFolder,
  },
  {
    id: "updates",
    labelKey: "settings.categories.updates.label",
    eyebrow: "UPDATES",
    descKey: "settings.categories.updates.desc",
    icon: IconDownload,
  },
  {
    id: "shortcuts",
    labelKey: "settings.categories.shortcuts.label",
    eyebrow: "SHORTCUTS",
    descKey: "settings.categories.shortcuts.desc",
    icon: IconKeyboard,
  },
] as const satisfies readonly CategoryMeta[];

export type CategoryLabelId = CategoryId;

/** Meta for the active category (falls back to the first entry). */
export function categoryMeta(id: string): CategoryMeta {
  return CATEGORIES.find((entry) => entry.id === id) ?? CATEGORIES[0];
}
