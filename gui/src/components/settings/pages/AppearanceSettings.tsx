import { useTranslation } from "react-i18next";
import { SKINS } from "../../../skins";
import { useStore } from "../../../store";
import {
  SettingsNumberInput,
  SettingsRow,
  SettingsSection,
  SettingsTextInput,
} from "../primitives";
import { SkinCard } from "../widgets";
import type { SectionProps } from "./sectionProps";

export function AppearanceSettings({ draft, patch }: SectionProps) {
  const { t } = useTranslation();
  const commitSkin = useStore((s) => s.commitSkin);
  return (
    <>
      <SettingsSection
        title={t("settings.appearance.skin.title")}
        hint={t("settings.appearance.skin.hint")}
      >
        <div className="skin-picker">
          {SKINS.map((skin) => (
            <SkinCard
              key={skin.id}
              skin={skin}
              active={draft.skin === skin.id}
              onSelect={(id) => {
                patch({ skin: id });
                void commitSkin(id);
              }}
            />
          ))}
        </div>
      </SettingsSection>

      <SettingsSection title={t("settings.appearance.font.title")}>
        <SettingsRow
          label={t("settings.appearance.font.family")}
          description={t("settings.appearance.font.familyDescription")}
        >
          <SettingsTextInput
            label={t("settings.appearance.font.family")}
            value={draft.font_family}
            width={320}
            onChange={(value) => patch({ font_family: value })}
          />
        </SettingsRow>
        <SettingsRow label={t("settings.appearance.font.size")}>
          <SettingsNumberInput
            label={t("settings.appearance.font.size")}
            value={draft.font_size}
            min={12}
            max={18}
            width={110}
            onChange={(value) => patch({ font_size: value })}
          />
        </SettingsRow>
      </SettingsSection>
    </>
  );
}
