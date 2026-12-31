import { Menu } from "@mantine/core";
import { useTranslation } from "react-i18next";
import type { VariableEnvironment } from "../types";

/**
 * Where the headers environment menu opens: the clicked `{{name}}`, the
 * environments that define it, and the token's pixel position inside
 * `.monaco-root`. `null` = closed.
 */
export interface VariableEnvAnchor {
  name: string;
  candidates: VariableEnvironment[];
  top: number;
  left: number;
}

/**
 * Ctrl+Click on a `{{variable}}` that has no single active environment:
 * `.headers.*` files (header rules never select one) and `.http` tabs
 * with no selected environment (or one that does not define the name)
 * let the user pick which environment's definition to jump to. Mirrors
 * `RequestIntentionMenu`'s caret anchor so both popups behave the same
 * inside the Monaco surface.
 */
export function VariableEnvMenu({
  anchor,
  onPick,
  onClose,
}: {
  anchor: VariableEnvAnchor | null;
  onPick: (candidate: VariableEnvironment) => void;
  onClose: () => void;
}) {
  const { t } = useTranslation();

  return (
    <Menu
      opened={anchor !== null}
      onChange={(open) => {
        if (!open) onClose();
      }}
      position="bottom-start"
      shadow="md"
      withInitialFocusPlaceholder={false}
      classNames={{
        dropdown: "tool-menu",
        item: "tool-menu-item",
        label: "tool-menu-label",
        divider: "tool-menu-divider",
      }}
    >
      <Menu.Target>
        {/* Zero-size token anchor inside .monaco-root (position:relative). */}
        <div
          style={{
            position: "absolute",
            top: anchor?.top ?? 0,
            left: anchor?.left ?? 0,
            width: 0,
            height: 0,
          }}
        />
      </Menu.Target>
      <Menu.Dropdown>
        <Menu.Label>{anchor ? t("editor.variableEnvMenu", { name: anchor.name }) : ""}</Menu.Label>
        {anchor?.candidates.map((candidate, index) => (
          <Menu.Item
            key={candidate.environment}
            title={candidate.file}
            data-autofocus={index === 0 || undefined}
            onClick={() => onPick(candidate)}
          >
            {candidate.environment}
          </Menu.Item>
        ))}
      </Menu.Dropdown>
    </Menu>
  );
}
