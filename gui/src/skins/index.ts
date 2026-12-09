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
import { readStorage, writeStorage } from "../storage";
import type { SkinKind } from "../types";

import "./console.css";
import "./rack.css";
import "./ide.css";

export type SkinNameKey = `skins.${SkinKind}.name`;
export type SkinDescKey = `skins.${SkinKind}.desc`;

export interface SkinMeta {
  id: SkinKind;
  /** Translation key for the display name. */
  nameKey: SkinNameKey;
  /** Mono slug shown in the preview card. */
  slug: string;
  /** Translation key for the one-line temperament description. */
  descKey: SkinDescKey;
}

export const SKINS = [
  {
    id: "console",
    nameKey: "skins.console.name",
    slug: "CONSOLE",
    descKey: "skins.console.desc",
  },
  {
    id: "rack",
    nameKey: "skins.rack.name",
    slug: "RACK",
    descKey: "skins.rack.desc",
  },
  {
    id: "ide",
    nameKey: "skins.ide.name",
    slug: "IDE",
    descKey: "skins.ide.desc",
  },
] as const satisfies readonly SkinMeta[];

const LS_SKIN = "httpc.skin";

/** Skin recorded before `settings.toml` loads (first-paint guard). */
export function readSkin(): SkinKind {
  const raw = readStorage(LS_SKIN);
  return SKINS.some((entry) => entry.id === raw) ? (raw as SkinKind) : "console";
}

/** Apply the skin to the document + remember it for next boot. */
export function applySkin(skin: SkinKind): void {
  document.documentElement.dataset.skin = skin;
  writeStorage(LS_SKIN, skin);
}

/** Mantine color ramp per skin (colors reuse the app's existing hues). */
const RAMPS: Record<SkinKind, { primary: string; colors: Record<string, MantineColorsTuple> }> = {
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
      Tooltip: {
        defaultProps: {
          openDelay: 400,
          closeDelay: 100,
          withArrow: true,
          position: "top",
          multiline: true,
          maw: 320,
          radius: "sm",
        },
      },
    },
  });
}
