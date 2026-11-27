import React from "react";
import ReactDOM from "react-dom/client";
import { MantineProvider } from "@mantine/core";
import "@fontsource/jetbrains-mono/400.css";
import "@fontsource/jetbrains-mono/500.css";
import "@fontsource/jetbrains-mono/700.css";
import "@fontsource/ibm-plex-sans/400.css";
import "@fontsource/ibm-plex-sans/500.css";
import "@fontsource/ibm-plex-sans/600.css";
import "@mantine/core/styles.css";
// Side-effect init: must run before App's module graph evaluates so the
// first render is already translated.
import "./i18n";
import App from "./App";
// After App so skin CSS lands after App.css (belt-and-braces: the
// `:root[data-skin]` blocks already win on specificity).
import { applySkin, buildTheme, readSkin } from "./skins";
import { useStore } from "./store";

// First paint: sync before React renders — settings.toml remains the
// source of truth and re-applies (correcting this) on session restore.
applySkin(readSkin());

/**
 * Design tokens live in App.css as CSS variables (shared base) plus
 * per-skin files in src/skins/; the Mantine theme mirrors the active
 * skin's accent so filled buttons and focus rings follow along.
 */
function Providers({ children }: { children: React.ReactNode }) {
  const skin = useStore((s) => s.settings?.skin) ?? readSkin();
  return (
    <MantineProvider theme={buildTheme(skin)} defaultColorScheme="dark">
      {children}
    </MantineProvider>
  );
}

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <Providers>
      <App />
    </Providers>
  </React.StrictMode>,
);
