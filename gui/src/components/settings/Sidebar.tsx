import { CATEGORIES } from "./catalog";

/**
 * Left navigation of the settings dialog: line icon + label per item,
 * soft dark-grey active fill with the brand accent edge and icon,
 * low-contrast idle state, light 140ms hover transitions.
 */
export function SettingsSidebar({
  active,
  onSelect,
}: {
  active: string;
  onSelect: (id: string) => void;
}) {
  return (
    <nav className="settings-nav" aria-label="设置分类">
      {CATEGORIES.map((entry) => {
        const Icon = entry.icon;
        return (
          <button
            key={entry.id}
            type="button"
            className={
              entry.id === active ? "settings-nav-item active" : "settings-nav-item"
            }
            onClick={() => onSelect(entry.id)}
          >
            <Icon size={16} strokeWidth={1.75} className="settings-nav-icon" aria-hidden />
            <span className="settings-nav-label">{entry.label}</span>
          </button>
        );
      })}
    </nav>
  );
}
