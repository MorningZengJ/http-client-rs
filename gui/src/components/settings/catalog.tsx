import {
  IconCode,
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
export interface CategoryMeta {
  id: string;
  /** Chinese nav label + panel title. */
  label: string;
  /** Mono English eyebrow above the title. */
  eyebrow: string;
  /** One-line purpose under the title. */
  desc: string;
  icon: typeof IconCode;
}

export const CATEGORIES: CategoryMeta[] = [
  {
    id: "general",
    label: "通用",
    eyebrow: "GENERAL",
    desc: "影响所有请求的执行与保存节奏",
    icon: IconLayoutGrid,
  },
  {
    id: "appearance",
    label: "外观",
    eyebrow: "APPEARANCE",
    desc: "皮肤、字体与字号",
    icon: IconPalette,
  },
  {
    id: "editor",
    label: "编辑器",
    eyebrow: "EDITOR",
    desc: "补全与文本显示行为",
    icon: IconCode,
  },
  {
    id: "proxy",
    label: "代理",
    eyebrow: "PROXY",
    desc: "请求经由哪条链路出站",
    icon: IconShare,
  },
  {
    id: "security",
    label: "安全",
    eyebrow: "SECURITY",
    desc: "TLS 证书校验策略",
    icon: IconShieldCheck,
  },
  {
    id: "workspace",
    label: "工作区",
    eyebrow: "WORKSPACE",
    desc: "目录树扫描时跳过哪些文件夹",
    icon: IconFolder,
  },
  {
    id: "shortcuts",
    label: "快捷键",
    eyebrow: "SHORTCUTS",
    desc: "编辑器内运行与补全的按键",
    icon: IconKeyboard,
  },
];

export type CategoryId = string;

/** Meta for the active category (falls back to the first entry). */
export function categoryMeta(id: string): CategoryMeta {
  return CATEGORIES.find((entry) => entry.id === id) ?? CATEGORIES[0];
}
