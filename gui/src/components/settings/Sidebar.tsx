import { useTranslation } from "react-i18next";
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
  const { t } = useTranslation();
  return (
    <nav className="settings-nav" aria-label={t("settings.navAria")}>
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
            <span className="settings-nav-label">{t(entry.labelKey)}</span>
          </button>
        );
      })}
    </nav>
  );
}
