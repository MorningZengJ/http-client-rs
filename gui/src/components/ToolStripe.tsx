import { memo } from "react";
import { EDGE_LABELS, EDGE_ZONES, TOOLS, useLayout, type EdgeId, type ZoneId } from "../layout";
import { useUnreadCount } from "../notifications";
import { consumeDragSuppress, startToolMove } from "../layoutDrag";
import { useTranslation } from "react-i18next";
import { formatBinding } from "../editor/shortcuts";
import { commandForTool } from "../keymap/commands";
import { resolveKeymap } from "../keymap/keymap";
import { useStore } from "../store";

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
export const ToolStripe = memo(function ToolStripe({ edge }: Props) {
  const { t } = useTranslation();
  const zones = useLayout((s) => s.zones);
  const visible = useLayout((s) => s.visible);
  const toggleTool = useLayout((s) => s.toggleTool);
  const unread = useUnreadCount();
  const consoleUnread = useStore((s) => s.scriptConsoleUnread);
  const streamUnread = useStore((s) => s.streamUnread);
  const settings = useStore((s) => s.settings);
  const keymap = resolveKeymap(settings);

  const [firstZone, secondZone] = EDGE_ZONES[edge];
  const group = (zone: ZoneId) =>
    zones[zone].map((id) => {
      const meta = TOOLS[id];
      const Icon = meta.icon;
      const shown = visible[id];
      const title = t(meta.titleKey);
      const commandId = commandForTool(id);
      const bindings = commandId ? (keymap[commandId] ?? []) : [];
      const binding = bindings.map(formatBinding).join(" / ");
      return (
        <button
          key={id}
          type="button"
          className={shown ? "stripe-btn active" : "stripe-btn"}
          data-tool={id}
          data-zone={zone}
          data-visible={shown}
          title={
            binding
              ? t("layout.stripeDragHint", { title, binding })
              : t("layout.stripeDragHintUnbound", { title })
          }
          aria-label={title}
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
          {id === "console" && consoleUnread && (
            <span className="stripe-badge stripe-badge-dot" aria-hidden />
          )}
          {id === "streams" && streamUnread && (
            <span className="stripe-badge stripe-badge-dot" aria-hidden />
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
      aria-label={t("layout.stripeAria", { edge: t(EDGE_LABELS[edge]) })}
    >
      <div className="stripe-group">{first}</div>
      <div className="stripe-spacer" />
      <div className="stripe-group">{second}</div>
    </div>
  );
});
