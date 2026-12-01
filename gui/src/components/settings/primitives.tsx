import type { ReactNode } from "react";
import {
  Button,
  ColorInput,
  NumberInput,
  Select,
  Switch,
  TextInput,
} from "@mantine/core";
import { IconFolderOpen } from "@tabler/icons-react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";

/**
 * Shared field styling for the Settings workspace. The `st-*` classes
 * carry the whole look (height, fill, border, focus) through Mantine's
 * classNames API — no `.mantine-*` selectors, one place to maintain.
 */
export const stField = {
  classNames: { input: "st-input", label: "st-label", description: "st-desc" },
} as const;

export const stTextarea = {
  classNames: { textarea: "st-textarea", label: "st-label", description: "st-desc" },
} as const;

/* ---- page head: mono eyebrow → title → purpose ---- */

/** Mono eyebrow → title → one-line purpose → hairline. */
export function SettingsHeader({
  eyebrow,
  title,
  desc,
}: {
  eyebrow: string;
  title: string;
  desc: string;
}) {
  return (
    <header className="settings-page-head">
      <span className="settings-eyebrow">{eyebrow}</span>
      <h1 className="settings-page-title">{title}</h1>
      <p className="settings-page-desc">{desc}</p>
    </header>
  );
}

/* ---- section + row: list style, hairline between rows ---- */

/** A semantic group of setting rows under an uppercase heading. */
export function SettingsSection({
  title,
  hint,
  children,
}: {
  title: string;
  hint?: string;
  children: ReactNode;
}) {
  return (
    <section className="settings-section">
      <header className="settings-section-head">
        <h3 className="settings-section-title">{title}</h3>
        {hint ? <p className="settings-section-hint">{hint}</p> : null}
      </header>
      <div className="settings-section-body">{children}</div>
    </section>
  );
}

/**
 * Label + description on the left, control on the right. Rows in the
 * same section are separated by a hairline automatically (CSS sibling
 * rule); `stacked` puts the control full-width below the text.
 */
export function SettingsRow({
  label,
  description,
  children,
  stacked,
}: {
  label: string;
  description?: string;
  children: ReactNode;
  stacked?: boolean;
}) {
  return (
    <div className={stacked ? "settings-row stacked" : "settings-row"}>
      <div className="settings-row-info">
        <div className="settings-row-label">{label}</div>
        {description ? (
          <div className="settings-row-desc">{description}</div>
        ) : null}
      </div>
      <div className="settings-row-control">{children}</div>
    </div>
  );
}

/** Hairline separator between rows inside a section. */
export function SettingsDivider() {
  return <div className="st-divider" role="separator" />;
}

/* ---- controls ---- */

export interface SettingsSelectProps {
  label?: string;
  ariaLabel?: string;
  value: string;
  data: { label: string; value: string }[];
  onChange: (value: string) => void;
  width?: number | string;
  disabled?: boolean;
}

export function SettingsSelect({
  label,
  ariaLabel,
  value,
  data,
  onChange,
  width = 204,
  disabled,
}: SettingsSelectProps) {
  return (
    <Select
      aria-label={ariaLabel ?? label}
      data={data}
      value={value}
      onChange={(next) => onChange(next ?? "")}
      allowDeselect={false}
      w={width}
      disabled={disabled}
      classNames={{ input: "st-input" }}
    />
  );
}

export interface SettingsTextInputProps {
  label?: string;
  value: string;
  onChange: (value: string) => void;
  placeholder?: string;
  width?: number | string;
  disabled?: boolean;
  type?: "text" | "password";
}

export function SettingsTextInput({
  label,
  value,
  onChange,
  placeholder,
  width = 240,
  disabled,
  type = "text",
}: SettingsTextInputProps) {
  return (
    <TextInput
      aria-label={label}
      value={value}
      placeholder={placeholder}
      type={type}
      w={width}
      disabled={disabled}
      {...stField}
      onChange={(event) => onChange(event.currentTarget.value)}
    />
  );
}

/**
 * Hex color swatch + picker for editor color settings. The picker emits
 * 6-digit hex; alpha-bearing colors use `SettingsTextInput` instead.
 */
export function SettingsColorInput({
  label,
  value,
  onChange,
  width = 170,
}: {
  label?: string;
  value: string;
  onChange: (value: string) => void;
  width?: number | string;
}) {
  return (
    <ColorInput
      aria-label={label}
      value={value}
      format="hex"
      w={width}
      {...stField}
      onChange={(next) => onChange(next)}
    />
  );
}

/**
 * Clamp a numeric field into `[min, max]` when it loses focus —
 * Mantine v9 dropped `clampOnBlur`, so range validation lives here
 * (typing stays free; the value settles before it can be saved).
 */
export function clampOnBlur(
  min: number,
  max: number,
  apply: (value: number) => void,
) {
  return (event: { currentTarget: { value: string } }) => {
    const parsed = Number(event.currentTarget.value);
    const value = Number.isFinite(parsed) ? Math.round(parsed) : min;
    const clamped = Math.min(max, Math.max(min, value));
    event.currentTarget.value = String(clamped);
    apply(clamped);
  };
}

export interface SettingsNumberInputProps {
  label?: string;
  value: number;
  onChange: (value: number) => void;
  min: number;
  max: number;
  step?: number;
  width?: number | string;
}

export function SettingsNumberInput({
  label,
  value,
  onChange,
  min,
  max,
  step,
  width = 132,
}: SettingsNumberInputProps) {
  return (
    <NumberInput
      aria-label={label}
      value={value}
      min={min}
      max={max}
      step={step}
      w={width}
      {...stField}
      onBlur={clampOnBlur(min, max, onChange)}
      onChange={(next) => {
        if (typeof next === "number") onChange(next);
      }}
    />
  );
}

/** Switch control wrapped in a standard settings row. */
export function SettingsSwitch({
  label,
  description,
  checked,
  onChange,
  disabled,
}: {
  label: string;
  description?: string;
  checked: boolean;
  onChange: (checked: boolean) => void;
  disabled?: boolean;
}) {
  return (
    <SettingsRow label={label} description={description}>
      <Switch
        size="sm"
        checked={checked}
        disabled={disabled}
        aria-label={label}
        onChange={(event) => onChange(event.currentTarget.checked)}
      />
    </SettingsRow>
  );
}

/** Text field + system directory picker for path settings. */
export function SettingsPathPicker({
  value,
  onChange,
  placeholder,
  inputLabel,
  browseLabel,
  clearLabel,
}: {
  value: string;
  onChange: (value: string) => void;
  placeholder?: string;
  inputLabel: string;
  browseLabel: string;
  clearLabel: string;
}) {
  const browse = () => {
    void openDialog({ directory: true, multiple: false })
      .then((selected) => {
        if (typeof selected === "string") onChange(selected);
      })
      .catch(() => {
        // Dialog unavailable (browser/mock) — typing still works.
      });
  };
  return (
    <div className="settings-path">
      <TextInput
        aria-label={inputLabel}
        value={value}
        placeholder={placeholder}
        classNames={{ input: "st-input" }}
        style={{ flex: 1 }}
        onChange={(event) => onChange(event.currentTarget.value)}
      />
      <Button
        size="xs"
        variant="default"
        leftSection={<IconFolderOpen size={14} />}
        onClick={browse}
      >
        {browseLabel}
      </Button>
      <Button
        size="xs"
        variant="subtle"
        disabled={value === ""}
        onClick={() => onChange("")}
      >
        {clearLabel}
      </Button>
    </div>
  );
}

/** Inline status line (update result, save errors, probe failures). */
export function SettingsStatus({
  tone = "muted",
  children,
}: {
  tone?: "muted" | "success" | "error" | "warning";
  children: ReactNode;
}) {
  return (
    <div className={`settings-status settings-status--${tone}`}>{children}</div>
  );
}
