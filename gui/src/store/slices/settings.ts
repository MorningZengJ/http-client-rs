import type { StateCreator } from "zustand";
import { ask } from "@tauri-apps/plugin-dialog";

import { api } from "../../api";
import i18n from "../../i18n";
import { notify } from "../../notifications";
import { applySkin } from "../../skins";
import type { AppState } from "../../store";
import type { AppSettings, SkinKind } from "../../types";
import { workspaceBridge } from "../../workspaceBridge";
import { SETTINGS_TAB_ID } from "../../workspaceModel";

export interface SettingsSlice {
  settings: AppSettings | null;
  settingsOpen: boolean;
  settingsActive: boolean;
  settingsCategory: string;
  settingsDirty: boolean;
  settingsSave: (() => Promise<void>) | null;
  setSettings: (settings: AppSettings) => void;
  commitSkin: (skin: SkinKind) => Promise<void>;
  openSettings: (category?: string) => void;
  closeSettings: () => void;
  activateSettings: () => void;
  requestCloseSettings: () => Promise<void>;
  setSettingsCategory: (category: string) => void;
  setSettingsDirty: (dirty: boolean) => void;
  registerSettingsSave: (save: (() => Promise<void>) | null) => void;
}

/** Settings snapshot, the Settings pseudo-tab, and its draft state. */
export const createSettingsSlice: StateCreator<AppState, [], [], SettingsSlice> = (set, get) => ({
  settings: null,
  settingsOpen: false,
  settingsActive: false,
  settingsCategory: "general",
  settingsDirty: false,
  settingsSave: null,

  setSettings(settings) {
    set({ settings });
  },

  async commitSkin(skin) {
    // Merge into the SAVED snapshot (not the dialog draft): like the
    // probe URL, this field commits on click without dragging other
    // unsaved edits to disk.
    const saved = get().settings;
    if (!saved) return;
    applySkin(skin);
    if (saved.skin === skin) return;
    try {
      const next = { ...saved, skin };
      await api.saveSettings(next);
      set({ settings: next });
    } catch (error) {
      notify({
        level: "error",
        title: i18n.t("store.settingsSaveFailedTitle"),
        detail: String(error),
        source: i18n.t("source.settings"),
      });
    }
  },

  openSettings(category) {
    // Reopening an already-open tab keeps its draft and last category; an
    // explicit category (status-bar proxy, a future deep link) routes the
    // existing view instead of resetting it.
    set({
      settingsOpen: true,
      settingsActive: true,
      settingsCategory: category ?? get().settingsCategory,
    });
    // Settings is a regular, draggable tab now: add it to the focused
    // window (or focus it when it is already open).
    workspaceBridge.addSettingsTab(i18n.t("settings.title"));
  },

  closeSettings() {
    set({
      settingsOpen: false,
      settingsActive: false,
      settingsDirty: false,
    });
    workspaceBridge.closeTab(SETTINGS_TAB_ID);
  },

  activateSettings() {
    if (!get().settingsOpen) return;
    set({ settingsActive: true });
    workspaceBridge.selectTab(SETTINGS_TAB_ID);
  },

  async requestCloseSettings() {
    if (get().settingsDirty) {
      let confirmed = true;
      try {
        confirmed = await ask(i18n.t("store.closeSettingsMessage"), {
          title: i18n.t("store.closeSettingsTitle"),
          kind: "warning",
          okLabel: i18n.t("store.closeSettingsDiscard"),
          cancelLabel: i18n.t("common.cancel"),
        });
      } catch {
        // No dialog backend (browser/mock): closing is the only sensible
        // outcome, same as the pre-tab close button.
      }
      if (!confirmed) return;
    }
    get().closeSettings();
  },

  setSettingsCategory(category) {
    set({ settingsCategory: category });
  },

  setSettingsDirty(dirty) {
    if (get().settingsDirty !== dirty) set({ settingsDirty: dirty });
  },

  registerSettingsSave(save) {
    set({ settingsSave: save });
  },
});
