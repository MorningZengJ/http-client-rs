import {
  IconCode,
  IconDownload,
  IconFolder,
  IconInfoCircle,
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
 *
 * Categories are grouped into three semantic rails; the order here
 * is the order shown in the rail.
 */
export type CategoryId =
  | "general"
  | "appearance"
  | "editor"
  | "shortcuts"
  | "proxy"
  | "security"
  | "workspace"
  | "updates"
  | "about";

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

const CATEGORY_LIST: readonly CategoryMeta[] = [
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
    id: "shortcuts",
    labelKey: "settings.categories.shortcuts.label",
    eyebrow: "SHORTCUTS",
    descKey: "settings.categories.shortcuts.desc",
    icon: IconKeyboard,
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
    id: "about",
    labelKey: "settings.categories.about.label",
    eyebrow: "ABOUT",
    descKey: "settings.categories.about.desc",
    icon: IconInfoCircle,
  },
];

/** Groups of categories, shown as small low-contrast rail titles. */
export interface SettingsGroup {
  id: string;
  /** Translation key for the group heading above its categories. */
  labelKey: `settings.groups.${string}`;
  categories: readonly CategoryMeta[];
}

export const SETTINGS_GROUPS = [
  {
    id: "preferences",
    labelKey: "settings.groups.preferences",
    categories: CATEGORY_LIST.slice(0, 4),
  },
  {
    id: "network",
    labelKey: "settings.groups.network",
    categories: CATEGORY_LIST.slice(4, 6),
  },
  {
    id: "application",
    labelKey: "settings.groups.application",
    categories: CATEGORY_LIST.slice(6),
  },
] as const satisfies readonly SettingsGroup[];

export type CategoryLabelId = CategoryId;

/** Is this string one of the known categories? */
export function isCategoryId(value: string): value is CategoryId {
  return CATEGORY_LIST.some((entry) => entry.id === value);
}

/** Meta for the active category (falls back to the first entry). */
export function categoryMeta(id: string): CategoryMeta {
  return CATEGORY_LIST.find((entry) => entry.id === id) ?? CATEGORY_LIST[0]!;
}
