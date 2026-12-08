import { memo } from "react";
import type { TabNode } from "react-resizable-panels";

import { registerHttpLanguage } from "../editor/httpLanguage";
import { registerHeadersTooling } from "../editor/headersLanguages";
import type { TabData } from "../workspaceModel";
import { BoundaryFallback, ErrorBoundary } from "./ErrorBoundary";
import { EditorTabContent } from "./editor/EditorTabContent";
import { SettingsView } from "./settings/SettingsView";

// Register language + theme at module load so they exist before the
// Editor component creates its instance (theme="httpc-dark").
registerHttpLanguage();
// Header-rule tooling: JSON/YAML schemas, the TOML language/completions
// and semantic header-name highlighting. Idempotent.
registerHeadersTooling();

/**
 * The content of one workspace tab: a file tab renders its own Monaco
 * editor; the Settings tab renders the Settings view.
 */
export const TabContent = memo(function TabContent({ tab }: { tab: TabNode<TabData> }) {
  if (tab.data.kind === "settings") return <SettingsTabContent />;
  return <EditorTabContent path={tab.id} />;
});

/** The Settings surface as a normal tab's content. */
function SettingsTabContent() {
  return (
    <div className="settings-surface">
      <ErrorBoundary fallback={(error) => <BoundaryFallback error={error} />}>
        <SettingsView />
      </ErrorBoundary>
    </div>
  );
}
