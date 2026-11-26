import {
  EDGE_ZONES,
  TOOLS,
  useLayout,
  type EdgeId,
  type ZoneId,
} from "../layout";
import { useUnreadCount } from "../notifications";
import { consumeDragSuppress, startToolMove } from "../layoutDrag";

interface Props {
  edge: EdgeId;
}

/**
 * IDEA-style icon stripe for one edge. Buttons follow their dock zone:
 * the edge's first zone groups at the start of the stripe (top for the
 * side stripes, left for the bottom one), the second zone groups at the
 * far end, with empty space between — so a tool docked bottom-right has
 * its icon in the bottom-right corner, not clustered with the others.
 * Hidden tools stay listed (dimmed); click toggles show/hide; press-and-
 * drag re-docks (the paired click after a real drag is suppressed).
 */
export function ToolStripe({ edge }: Props) {
  const zones = useLayout((s) => s.zones);
  const visible = useLayout((s) => s.visible);
  const toggleTool = useLayout((s) => s.toggleTool);
  const unread = useUnreadCount();

  const [firstZone, secondZone] = EDGE_ZONES[edge];
  const group = (zone: ZoneId) =>
    zones[zone].map((id) => {
      const meta = TOOLS[id];
      const Icon = meta.icon;
      const shown = visible[id];
      return (
        <button
          key={id}
          type="button"
          className={shown ? "stripe-btn active" : "stripe-btn"}
          data-tool={id}
          data-zone={zone}
          data-visible={shown}
          title={`${meta.title} (Alt+${meta.alt}) — 拖动可重新停靠`}
          aria-label={meta.title}
          aria-pressed={shown}
          onPointerDown={(e) => startToolMove(id, e)}
          onClick={() => {
            if (consumeDragSuppress()) return;
            toggleTool(id);
          }}
        >
          <Icon size={16} strokeWidth={1.75} />
          {id === "notifications" && unread > 0 && (
            <span className="stripe-badge">{unread > 9 ? "9+" : unread}</span>
          )}
        </button>
      );
    });

  const first = group(firstZone);
  const second = group(secondZone);
  if (first.length === 0 && second.length === 0) return null;

  return (
    <div
      className={`stripe stripe-${edge}`}
      role="toolbar"
      aria-orientation={edge === "bottom" ? "horizontal" : "vertical"}
      aria-label={`${edge} tool window bar`}
    >
      <div className="stripe-group">{first}</div>
      <div className="stripe-spacer" />
      <div className="stripe-group">{second}</div>
    </div>
  );
}
