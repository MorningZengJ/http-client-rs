import { Menu } from "@mantine/core";
import { IconDotsVertical, IconGripVertical, IconX } from "@tabler/icons-react";
import { useRef, useState, type CSSProperties, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { TOOLS, ZONES, ZONE_LABELS, useLayout, type ToolId, type ZoneId } from "../layout";
import { startToolMove } from "../layoutDrag";
import { Hint } from "./Hint";

interface Props {
  id: ToolId;
  zone: ZoneId;
  style?: CSSProperties;
  children: ReactNode;
}

/**
 * Draggable tool window: header (grip + icon + title + close + ⋮ menu)
 * over panel content. Header drag re-docks the window to one of the
 * six zones; the menu offers the same moves without dragging, close
 * hides the window (Alt+N / stripe brings it back). Buttons in the
 * header never start a drag.
 */
export function ToolWindow({ id, zone, style, children }: Props) {
  const { t } = useTranslation();
  const meta = TOOLS[id];
  const title = t(meta.titleKey);
  const moveTool = useLayout((s) => s.moveTool);
  const hideTool = useLayout((s) => s.hideTool);
  const [menuOpen, setMenuOpen] = useState(false);
  const optionsRef = useRef<HTMLButtonElement>(null);
  const Icon = meta.icon;

  return (
    <div className="tool-window" data-tool={id} style={style}>
      <div
        className="tool-header"
        aria-label={t("layout.toolHeaderAria", { title })}
        onPointerDown={(e) => startToolMove(id, e)}
        onContextMenu={(e) => {
          e.preventDefault();
          setMenuOpen(true);
        }}
      >
        <Hint label={t("layout.stripeDragHintUnbound", { title })}>
          <span className="tool-grip" aria-hidden>
            <IconGripVertical size={12} />
          </span>
        </Hint>
        <span className="tool-icon" aria-hidden>
          <Icon size={14} />
        </span>
        <Hint label={title}>
          <span className="tool-title">{title}</span>
        </Hint>
        <Hint label={t("layout.closeTool", { title })}>
          <button
            type="button"
            className="tool-menu-btn"
            aria-label={t("layout.closeTool", { title })}
            onPointerDown={(e) => e.stopPropagation()}
            onClick={() => hideTool(id)}
          >
            <IconX size={14} />
          </button>
        </Hint>
        <Hint target={optionsRef} label={t("layout.toolOptionsHint", { title })} />
        <Menu
          opened={menuOpen}
          onChange={setMenuOpen}
          position="bottom-end"
          shadow="md"
          classNames={{
            dropdown: "tool-menu",
            item: "tool-menu-item",
            label: "tool-menu-label",
            divider: "tool-menu-divider",
          }}
        >
          <Menu.Target>
            <button
              ref={optionsRef}
              type="button"
              className="tool-menu-btn"
              aria-label={t("layout.toolOptionsAria", { title })}
              onPointerDown={(e) => e.stopPropagation()}
              onClick={() => setMenuOpen((v) => !v)}
            >
              <IconDotsVertical size={14} />
            </button>
          </Menu.Target>
          <Menu.Dropdown>
            <Menu.Label>{t("layout.moveTo")}</Menu.Label>
            {ZONES.map((target) => (
              <Menu.Item
                key={target}
                disabled={target === zone}
                onClick={() => moveTool(id, target)}
              >
                {t(ZONE_LABELS[target])}
              </Menu.Item>
            ))}
            <Menu.Divider />
            <Menu.Item onClick={() => hideTool(id)}>{t("layout.hide")}</Menu.Item>
          </Menu.Dropdown>
        </Menu>
      </div>
      <div className="tool-content">{children}</div>
    </div>
  );
}
