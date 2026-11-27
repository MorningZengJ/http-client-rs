import { useEffect, useState } from "react";
import { Select } from "@mantine/core";
import {
  IconChevronDown,
  IconCircleFilled,
  IconCode,
  IconGlobe,
  IconLoader2,
  IconSettings,
  IconWifi,
  IconWifiOff,
} from "@tabler/icons-react";
import { activeTab, useStore } from "../store";
import { api } from "../api";
import { displayLanguageForPath } from "../editor/fileLanguage";
import { formatBinding } from "../editor/shortcuts";
import { formatBytes } from "../format";
import { useActiveErrorCount } from "../notifications";

/** Strip scheme + credentials from a proxy URL for display. */
function prettyProxy(url: string): string {
  return url.replace(/^[a-z0-9+.-]+:\/\//i, "").replace(/^[^@/]*@/, "");
}

/**
 * Bottom status bar: run state · environment (kept in lockstep with
 * the toolbar's Select — both bind to `tab.activeEnv`) · effective
 * proxy (click opens settings on the 代理 page) · editor readout
 * (language · Ln/Col · encoding · size · 格式化, left of Online) ·
 * network state (click toggles simulated offline, which fails runs
 * fast) · settings gear.
 */
export function StatusBar() {
  const tab = useStore(activeTab);
  const running = useStore((s) => s.running);
  // Error lamp = an error banner is still shown or queued; closing all
  // error banners returns to Ready. Unread state lives on the stripe
  // badge, so opening the log does not clear this lamp.
  const activeErrors = useActiveErrorCount();
  const settings = useStore((s) => s.settings);
  const setActiveEnv = useStore((s) => s.setActiveEnv);
  const offline = useStore((s) => s.offline);
  const toggleOffline = useStore((s) => s.toggleOffline);
  const cursor = useStore((s) => s.cursor);
  const formatter = useStore((s) => s.formatter);

  const [online, setOnline] = useState(() => navigator.onLine);
  const [systemProxy, setSystemProxy] = useState<string | null>(null);

  useEffect(() => {
    const up = () => setOnline(true);
    const down = () => setOnline(false);
    window.addEventListener("online", up);
    window.addEventListener("offline", down);
    return () => {
      window.removeEventListener("online", up);
      window.removeEventListener("offline", down);
    };
  }, []);

  // Re-resolve after every settings change (save, skin commit, probe).
  useEffect(() => {
    if (!settings) return;
    let alive = true;
    void api
      .effectiveProxy()
      .then((url) => {
        if (alive) setSystemProxy(url);
      })
      .catch(() => {
        if (alive) setSystemProxy(null);
      });
    return () => {
      alive = false;
    };
  }, [settings]);

  const proxy = settings?.proxy;
  const proxyLabel = !proxy
    ? "—"
    : proxy.mode === "direct"
      ? "不代理"
      : proxy.mode === "manual"
        ? `${proxy.manual.host}:${proxy.manual.port}`
        : systemProxy
          ? prettyProxy(systemProxy)
          : "系统代理";

  const isHttp = tab?.kind === "http";
  const envData = (tab?.environments ?? []).map((env) => ({
    value: env,
    label: env,
  }));

  return (
    <footer className="status-bar">
      <span className="st-seg">
        {running ? (
          <>
            <IconLoader2 size={12} className="st-spin" />
            Running…
          </>
        ) : activeErrors > 0 ? (
          <>
            <IconCircleFilled size={8} className="st-dot-err" />
            Error
          </>
        ) : (
          <>
            <IconCircleFilled size={8} className="st-dot-ready" />
            Ready
          </>
        )}
      </span>

      <span className="st-spacer" />

      <span className="st-seg st-env-seg">
        <span className="st-seg-label">Environment:</span>
        {tab && isHttp ? (
          <Select
            className="status-env"
            classNames={{ input: "status-env-input" }}
            size="xs"
            allowDeselect
            placeholder="environment"
            data={envData}
            value={tab.activeEnv}
            comboboxProps={{
              position: "top",
              middlewares: { flip: false, shift: true },
            }}
            onChange={(value) => setActiveEnv(value)}
          />
        ) : (
          <span className="st-seg-dim">—</span>
        )}
      </span>

      <button
        type="button"
        className="st-seg st-seg-btn"
        title="打开代理设置"
        onClick={() => useStore.getState().openSettings("proxy")}
      >
        <IconGlobe size={14} />
        <span>Proxy: {proxyLabel}</span>
        <IconChevronDown size={12} />
      </button>

      <span className="st-spacer" />

      {/* Editor readout (was its own row under the buffer): language ·
          cursor · encoding · size · 格式化, parked left of Online.
          Hidden with no open tab. */}
      {tab && (
        <>
          <span className="st-seg">
            <span className="lang-chip">
              {displayLanguageForPath(tab.path)}
            </span>
            <span>
              Ln {cursor.line}, Col {cursor.column}
            </span>
            <span>UTF-8</span>
            <span>{formatBytes(new TextEncoder().encode(tab.content).length)}</span>
          </span>
          <button
            type="button"
            className="st-seg st-seg-btn"
            title={`格式化（${formatBinding(settings?.format_key ?? "ctrl+alt+l")}）—— 选中时格式化选区，否则格式化整个文件`}
            onClick={() => void formatter?.()}
          >
            <IconCode size={14} />
            格式化
          </button>
        </>
      )}

      {/* Real network state OR the simulated offline toggle — either
          one shows Offline; clicking flips the simulated flag. */}
      <button
        type="button"
        className="st-seg st-seg-btn"
        title={
          offline
            ? "已断网（点击恢复网络）"
            : "点击断开网络（模拟离线，运行将失败）"
        }
        aria-label={offline ? "恢复网络" : "断开网络"}
        onClick={toggleOffline}
      >
        {online && !offline ? (
          <>
            <IconWifi size={14} />
            Online
          </>
        ) : (
          <>
            <IconWifiOff size={14} className="st-offline" />
            Offline
          </>
        )}
      </button>

      <button
        type="button"
        className="st-seg st-seg-btn"
        title="Open settings"
        aria-label="Settings"
        onClick={() => useStore.getState().openSettings()}
      >
        <IconSettings size={14} />
      </button>
    </footer>
  );
}
