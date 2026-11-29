import { useTranslation } from "react-i18next";
import { SETTINGS_GROUPS } from "./catalog";
import type { CategoryId } from "./catalog";

/**
 * Left navigation of the settings workspace: semantic group titles
 * above line-icon categories. Soft low-saturation fill with a 2px
 * accent edge for the selected item, light hover transitions.
 */
export function SettingsSidebar({
  active,
  onSelect,
}: {
  active: CategoryId;
  onSelect: (id: CategoryId) => void;
}) {
  const { t } = useTranslation();
  return (
    <nav className="settings-rail" aria-label={t("settings.navAria")}>
      {SETTINGS_GROUPS.map((group) => (
        <div className="settings-rail-group" key={group.id}>
          <div className="settings-rail-title">{t(group.labelKey)}</div>
          {group.categories.map((entry) => {
            const Icon = entry.icon;
            const isActive = entry.id === active;
            return (
              <button
                key={entry.id}
                type="button"
                className={
                  isActive ? "settings-rail-item active" : "settings-rail-item"
                }
                aria-current={isActive ? "page" : undefined}
                aria-label={t(entry.labelKey)}
                title={t(entry.labelKey)}
                onClick={() => onSelect(entry.id)}
              >
                <Icon
                  size={16}
                  strokeWidth={1.75}
                  className="settings-rail-icon"
                  aria-hidden
                />
                <span className="settings-rail-label">{t(entry.labelKey)}</span>
              </button>
            );
          })}
        </div>
      ))}
    </nav>
  );
}
