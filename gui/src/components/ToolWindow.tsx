import { Menu } from "@mantine/core";
import { IconDotsVertical, IconGripVertical } from "@tabler/icons-react";
import { useState, type CSSProperties, type ReactNode } from "react";
import { TOOLS, ZONES, ZONE_LABELS, useLayout, type ToolId, type ZoneId } from "../layout";
import { startToolMove } from "../layoutDrag";

interface Props {
  id: ToolId;
  zone: ZoneId;
  style?: CSSProperties;
  children: ReactNode;
}

/**
 * Draggable tool window: header (grip + title + ⋮ menu) over panel content.
 * Header drag re-docks the window to one of the six zones; the menu
 * offers the same moves without dragging. Buttons in the header never
 * start a drag.
 */
export function ToolWindow({ id, zone, style, children }: Props) {
  const meta = TOOLS[id];
  const moveTool = useLayout((s) => s.moveTool);
  const hideTool = useLayout((s) => s.hideTool);
  const [menuOpen, setMenuOpen] = useState(false);

  return (
    <div className="tool-window" data-tool={id} style={style}>
      <div
        className="tool-header"
        aria-label={`${meta.title} tool window header`}
        onPointerDown={(e) => startToolMove(id, e)}
        onContextMenu={(e) => {
          e.preventDefault();
          setMenuOpen(true);
        }}
      >
        <span className="tool-grip" aria-hidden>
          <IconGripVertical size={12} />
        </span>
        <span className="tool-title">{meta.title}</span>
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
              type="button"
              className="tool-menu-btn"
              aria-label={`${meta.title} options`}
              onPointerDown={(e) => e.stopPropagation()}
              onClick={() => setMenuOpen((v) => !v)}
            >
              <IconDotsVertical size={14} />
            </button>
          </Menu.Target>
          <Menu.Dropdown>
            <Menu.Label>移动到</Menu.Label>
            {ZONES.map((target) => (
              <Menu.Item
                key={target}
                disabled={target === zone}
                onClick={() => moveTool(id, target)}
              >
                {ZONE_LABELS[target]}
              </Menu.Item>
            ))}
            <Menu.Divider />
            <Menu.Item onClick={() => hideTool(id)}>隐藏</Menu.Item>
          </Menu.Dropdown>
        </Menu>
      </div>
      <div className="tool-content">{children}</div>
    </div>
  );
}
