import React from "react";
import ReactDOM from "react-dom/client";
import { MantineProvider, createTheme } from "@mantine/core";
import "@fontsource/jetbrains-mono/400.css";
import "@fontsource/jetbrains-mono/500.css";
import "@fontsource/jetbrains-mono/700.css";
import "@fontsource/ibm-plex-sans/400.css";
import "@fontsource/ibm-plex-sans/500.css";
import "@fontsource/ibm-plex-sans/600.css";
import "@mantine/core/styles.css";
import App from "./App";

/**
 * Design tokens live in App.css as CSS variables; the Mantine theme maps
 * the same values so components (Select, Alert, Collapse…) match.
 */
const theme = createTheme({
  primaryColor: "lamp",
  defaultRadius: "sm",
  fontFamily: "'IBM Plex Sans', system-ui, sans-serif",
  headings: {
    fontFamily: "'JetBrains Mono', ui-monospace, monospace",
  },
  colors: {
    // Single-hue ramp derived from the lamp amber for Mantine components.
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
    ink: [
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
    ],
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

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <MantineProvider theme={theme} defaultColorScheme="dark">
      <App />
    </MantineProvider>
  </React.StrictMode>,
);
