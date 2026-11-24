import { ActionIcon, TextInput } from "@mantine/core";
import { IconCheck, IconX } from "@tabler/icons-react";
import { bindingFromEvent, formatBinding } from "../../editor/shortcuts";
import type { SkinMeta } from "../../skins";
import type { ProbeResult, ProxyMode, SkinKind } from "../../types";
import { stField } from "./primitives";

export interface ProbeState {
  url: string;
  loading: boolean;
  result: ProbeResult | null;
  error: string | null;
}

/** Host of a probe URL for the instrument's meta line, or the raw text. */
function hostOf(url: string): string {
  try {
    return new URL(url).host || url;
  } catch {
    return url || "—";
  }
}

/** Status class for the instrument: idle / 2xx / coded / red on failure. */
function probeStatusClass(result: ProbeResult | null): string {
  if (!result) return "probe-idle";
  if (result.success) return "status-2xx";
  const code = result.status_code ?? 0;
  if (code >= 500) return "status-5xx";
  if (code >= 400) return "status-4xx";
  if (code >= 300) return "status-3xx";
  return "status-4xx"; // transport failure reads in the alert hue
}

/**
 * The dialog's signature: a connection probe rendered as the response
 * panel's instrument — status strip, big glowing latency, mono meta.
 * The key remounts on each result so `readout-in` replays (reduced
 * motion is handled by the shared `.readout` guard in App.css).
 */
export function ProbeInstrument({
  probe,
  mode,
}: {
  probe: ProbeState;
  mode: ProxyMode;
}) {
  const result = probe.result;
  const host = hostOf(probe.url);
  return (
    <div
      className={`readout probe-instrument ${probeStatusClass(result)}`}
      key={result ? `r-${result.latency_ms}-${result.status_code ?? "e"}` : "idle"}
    >
      <div className="status-line">
        <span className="code">{result ? result.latency_ms : "—"}</span>
        <span className="reason">{result ? "ms" : ""}</span>
      </div>
      <div className="meta">
        <span>
          {result ? (
            result.success ? (
              <>
                <IconCheck size={12} className="probe-meta-icon" />
                {` 可连接 · HTTP ${result.status_code} · ${mode} · ${host}`}
              </>
            ) : (
              <>
                <IconX size={12} className="probe-meta-icon" />
                {` ${result.error_kind ?? "failed"} · ${mode} · ${host}`}
              </>
            )
          ) : (
            "输入地址，测试当前代理能否出站"
          )}
        </span>
      </div>
    </div>
  );
}

/**
 * One skin = one preview card whose mini picture is real: rail rows
 * with the lit selection edge, a mini instrument (strip + glowing
 * number), an accent swatch bar — all resolving through the target
 * skin's own tokens (`data-skin-id` scope).
 */
export function SkinCard({
  skin,
  active,
  onSelect,
}: {
  skin: SkinMeta;
  active: boolean;
  onSelect: (id: SkinKind) => void;
}) {
  return (
    <button
      type="button"
      className={active ? "skin-card active" : "skin-card"}
      data-skin-id={skin.id}
      aria-pressed={active}
      onClick={() => onSelect(skin.id)}
    >
      <div className="skin-mini" aria-hidden="true">
        <div className="skin-mini-rail">
          <span className="skin-mini-row active" />
          <span className="skin-mini-row" />
          <span className="skin-mini-row" />
        </div>
        <div className="skin-mini-readout">
          <div className="skin-mini-num">207</div>
          <div className="skin-mini-line" />
        </div>
        <div className="skin-mini-bar">
          <i />
          <i />
          <i />
        </div>
      </div>
      <div className="skin-card-meta">
        <span className="skin-card-slug">{skin.slug}</span>
        <span className="skin-card-name">{skin.name}</span>
        <span className="skin-card-check">
          <IconCheck size={14} />
        </span>
      </div>
      <div className="skin-card-desc">{skin.desc}</div>
    </button>
  );
}

/** Captures the next key combination as a stored binding string. */
export function KeyBindingInput({
  label,
  value,
  onChange,
}: {
  label: string;
  value: string;
  onChange: (binding: string) => void;
}) {
  return (
    <TextInput
      label={label}
      description={value ? undefined : "点击输入框后按下组合键"}
      value={formatBinding(value)}
      placeholder="未设置"
      readOnly
      {...stField}
      onKeyDown={(event) => {
        event.preventDefault();
        event.stopPropagation();
        const binding = bindingFromEvent(event.nativeEvent);
        if (binding) onChange(binding);
      }}
      rightSection={
        value ? (
          <ActionIcon
            variant="subtle"
            size="sm"
            aria-label="清除快捷键"
            onClick={() => onChange("")}
          >
            <IconX size={14} />
          </ActionIcon>
        ) : null
      }
    />
  );
}
