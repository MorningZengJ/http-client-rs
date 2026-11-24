/**
 * Skin registry: one visual skin = one CSS file in this directory plus
 * one entry below. Core styles (App.css) never branch on skin ids —
 * they consume the tokens each skin file declares.
 *
 * Every skin file owns BOTH scopes and is therefore self-contained:
 *   :root[data-skin="x"]           — tokens applied app-wide
 *   .skin-card[data-skin-id="x"]   — tokens for the appearance-page
 *                                    preview card (true preview no
 *                                    matter which skin is active)
 */
import { createTheme, type MantineColorsTuple } from "@mantine/core";
import type { SkinKind } from "../types";

import "./console.css";
import "./rack.css";
import "./ide.css";

export interface SkinMeta {
  id: SkinKind;
  /** Chinese display name. */
  name: string;
  /** Mono slug shown in the preview card. */
  slug: string;
  /** One-line temperament description. */
  desc: string;
}

export const SKINS: SkinMeta[] = [
  {
    id: "console",
    name: "控制台",
    slug: "CONSOLE",
    desc: "墨蓝黑底，指示灯琥珀——现在的样子",
  },
  {
    id: "rack",
    name: "机架",
    slug: "RACK",
    desc: "钣金浮雕与 LED，触感优先",
  },
  {
    id: "ide",
    name: "精密 IDE",
    slug: "IDE",
    desc: "钢蓝、全平、高密度",
  },
];

const LS_SKIN = "httpc.skin";

/** Skin recorded before `settings.toml` loads (first-paint guard). */
export function readSkin(): SkinKind {
  const raw = localStorage.getItem(LS_SKIN);
  return SKINS.some((entry) => entry.id === raw) ? (raw as SkinKind) : "console";
}

/** Apply the skin to the document + remember it for next boot. */
export function applySkin(skin: SkinKind): void {
  document.documentElement.dataset.skin = skin;
  localStorage.setItem(LS_SKIN, skin);
}

/** Mantine color ramp per skin (colors reuse the app's existing hues). */
const RAMPS: Record<
  SkinKind,
  { primary: string; colors: Record<string, MantineColorsTuple> }
> = {
  console: {
    primary: "lamp",
    colors: {
      lamp: [
        "#FFF4E0",
        "#FFE7BC",
        "#FFD58A",
        "#FCC25A",
        "#F2A93B",
        "#DE9224",
        "#C47B18",
        "#A66412",
        "#854F0E",
        "#633A0A",
      ],
    },
  },
  rack: {
    primary: "led",
    colors: {
      // Warm-orange LED ramp centered on #ff9f43 (--m-put family).
      led: [
        "#FFF3E6",
        "#FFE4C7",
        "#FFD0A3",
        "#FFB677",
        "#FF9F43",
        "#E88A2E",
        "#CF7522",
        "#B25F19",
        "#8F4A12",
        "#6B370D",
      ],
    },
  },
  ide: {
    primary: "steel",
    colors: {
      // Steel-blue ramp centered on #6ba3f7 (s3xx family).
      steel: [
        "#E6F0FF",
        "#CCE1FF",
        "#AAD0FF",
        "#8BBEFF",
        "#6BA3F7",
        "#4F8CE8",
        "#3A75CC",
        "#2D5EA8",
        "#234B85",
        "#1B3963",
      ],
    },
  },
};

const INK_RAMP: MantineColorsTuple = [
  "#F0F2F6",
  "#E7E9EE",
  "#8B93A3",
  "#7A8294",
  "#5F6675",
  "#4A505D",
  "#3A3F4B",
  "#2A303C",
  "#1A1F29",
  "#0E1116",
];

/**
 * Mantine theme for a skin. Structure (fonts, sizes, components) is
 * shared — only the primary ramp differs, so filled buttons/focus rings
 * follow the active accent.
 */
export function buildTheme(skin: SkinKind) {
  const ramp = RAMPS[skin] ?? RAMPS.console;
  return createTheme({
    primaryColor: ramp.primary,
    defaultRadius: "sm",
    fontFamily: "'IBM Plex Sans', system-ui, sans-serif",
    headings: {
      fontFamily: "'JetBrains Mono', ui-monospace, monospace",
    },
    colors: {
      ...ramp.colors,
      ink: INK_RAMP,
    },
    components: {
      Select: {
        defaultProps: {
          size: "xs",
          comboboxProps: { withinPortal: true },
        },
      },
      Button: {
        defaultProps: { size: "xs" },
      },
    },
  });
}
