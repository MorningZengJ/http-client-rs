import { useMemo, useState } from "react";
import { ActionIcon, Button, Text, TextInput, Tooltip } from "@mantine/core";
import {
  IconArrowBackUp,
  IconPlus,
  IconSearch,
} from "@tabler/icons-react";
import { useTranslation } from "react-i18next";
import {
  formatBinding,
  normalizeBinding,
} from "../../../editor/shortcuts";
import {
  COMMANDS,
  COMMANDS_BY_ID,
  COMMAND_GROUPS,
  defaultBindingsFor,
  type CommandId,
} from "../../../keymap/commands";
import {
  keymapConflicts,
  matchesCommandSearch,
  normalizeBindings,
  resolveKeymap,
} from "../../../keymap/keymap";
import { detectOs } from "../../../keymap/os";
import {
  SettingsRow,
  SettingsSection,
  SettingsStatus,
  stField,
} from "../primitives";
import { KeyBindingInput } from "../widgets";
import type { SectionProps } from "./sectionProps";

/**
 * VS Code-style keyboard shortcut editor: searchable command list,
 * click-to-record fields, multiple bindings per command, per-command
 * and global reset, and conflict detection that blocks saving.
 */
export function ShortcutSettings({ draft, patch }: SectionProps) {
  const { t } = useTranslation();
  const [query, setQuery] = useState("");
  const [addingFor, setAddingFor] = useState<CommandId | null>(null);
  const os = detectOs();

  const keymap = useMemo(() => resolveKeymap(draft, os), [draft, os]);
  const conflicts = useMemo(() => keymapConflicts(keymap), [keymap]);
  const labelFor = (id: CommandId) => t(COMMANDS_BY_ID[id].labelKey);

  const setBindings = (id: CommandId, bindings: string[]) => {
    patch({
      keybindings: {
        ...draft.keybindings,
        [id]: normalizeBindings(bindings),
      },
    });
  };

  const visible = COMMANDS.filter((command) =>
    matchesCommandSearch(
      query,
      t(command.labelKey),
      t(command.descKey),
      command.id,
      keymap[command.id] ?? [],
    ),
  );
  const groups = COMMAND_GROUPS.map((group) => ({
    group,
    commands: visible.filter((command) => command.group === group.id),
  })).filter((entry) => entry.commands.length > 0);

  const restoreAll = () => {
    const next: Record<string, string[]> = {};
    for (const command of COMMANDS) {
      next[command.id] = [...defaultBindingsFor(command, os)];
    }
    patch({ keybindings: next });
  };

  return (
    <>
      <TextInput
        className="kb-search"
        value={query}
        onChange={(event) => setQuery(event.currentTarget.value)}
        placeholder={t("settings.shortcuts.searchPlaceholder")}
        leftSection={<IconSearch size={14} />}
        aria-label={t("settings.shortcuts.searchPlaceholder")}
        mb="sm"
        {...stField}
      />

      {conflicts.length > 0 && (
        <SettingsStatus tone="error">
          <div>{t("settings.shortcuts.conflictSummary")}</div>
          {conflicts.map((conflict) => (
            <div key={conflict.binding}>
              {t("settings.shortcuts.conflictDetail", {
                binding: formatBinding(conflict.binding),
                commands: conflict.commandIds.map(labelFor).join(" / "),
              })}
            </div>
          ))}
        </SettingsStatus>
      )}

      {visible.length === 0 ? (
        <Text size="sm" c="dimmed">
          {t("settings.shortcuts.noMatches", { query })}
        </Text>
      ) : (
        groups.map(({ group, commands }) => (
          <SettingsSection key={group.id} title={t(group.labelKey)}>
            {commands.map((command) => {
              const id = command.id;
              const bindings = keymap[id] ?? [];
              const defaults = defaultBindingsFor(command, os);
              const isDefault =
                JSON.stringify(bindings.map(normalizeBinding)) ===
                JSON.stringify(defaults.map(normalizeBinding));
              const rowConflicts = conflicts.filter((conflict) =>
                conflict.commandIds.includes(id),
              );
              return (
                <SettingsRow
                  key={id}
                  label={t(command.labelKey)}
                  description={t(command.descKey)}
                >
                  <div className="kb-control">
                    {bindings.map((binding, index) => (
                      <KeyBindingInput
                        key={`${id}-${index}-${binding}`}
                        label={t(command.labelKey)}
                        value={binding}
                        width={176}
                        onChange={(next) => {
                          if (!next) {
                            setBindings(
                              id,
                              bindings.filter((_, position) => position !== index),
                            );
                            return;
                          }
                          setBindings(
                            id,
                            bindings.map((value, position) =>
                              position === index ? next : value,
                            ),
                          );
                        }}
                      />
                    ))}

                    {addingFor === id && (
                      <KeyBindingInput
                        autoFocus
                        label={t(command.labelKey)}
                        value=""
                        width={176}
                        onChange={(next) => {
                          setAddingFor(null);
                          if (!bindings.includes(next)) {
                            setBindings(id, [...bindings, next]);
                          }
                        }}
                        onCancel={() => setAddingFor(null)}
                      />
                    )}

                    {bindings.length === 0 && (
                      <Text size="sm" c="dimmed">
                        {t("settings.shortcuts.unbound")}
                      </Text>
                    )}

                    <Button
                      size="xs"
                      variant="light"
                      leftSection={<IconPlus size={12} />}
                      onClick={() => setAddingFor(id)}
                    >
                      {t("settings.shortcuts.addBinding")}
                    </Button>

                    <Tooltip label={t("settings.shortcuts.resetCommand")}>
                      <ActionIcon
                        variant="subtle"
                        size="sm"
                        disabled={isDefault}
                        aria-label={t("settings.shortcuts.resetCommand")}
                        onClick={() => setBindings(id, [...defaults])}
                      >
                        <IconArrowBackUp size={14} />
                      </ActionIcon>
                    </Tooltip>

                    {rowConflicts.map((conflict) => (
                      <div className="kb-conflict" key={conflict.binding}>
                        <SettingsStatus tone="error">
                          {t("settings.shortcuts.conflictDetail", {
                            binding: formatBinding(conflict.binding),
                            commands: conflict.commandIds
                              .map(labelFor)
                              .join(" / "),
                          })}
                        </SettingsStatus>
                      </div>
                    ))}
                  </div>
                </SettingsRow>
              );
            })}
          </SettingsSection>
        ))
      )}

      <div className="kb-footer">
        <Button size="xs" variant="light" onClick={restoreAll}>
          {t("settings.shortcuts.resetAll")}
        </Button>
      </div>

      <Text size="sm" c="dimmed" mt="sm">
        {t("settings.shortcuts.fixed")}
      </Text>
    </>
  );
}
