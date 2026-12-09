import { memo, useEffect, useMemo, useState } from "react";
import { Select } from "@mantine/core";
import { useTranslation } from "react-i18next";
import { useShallow } from "zustand/react/shallow";
import {
  IconChevronDown,
  IconCircleCheck,
  IconCircleFilled,
  IconCode,
  IconDownload,
  IconGlobe,
  IconLoader2,
  IconSettings,
  IconWifi,
  IconWifiOff,
} from "@tabler/icons-react";
import { activeContent, activeTabMeta, useStore } from "../store";
import { api } from "../api";
import { displayLanguageForPath } from "../editor/fileLanguage";
import { formatBinding } from "../editor/shortcuts";
import { resolveKeymap } from "../keymap/keymap";
import { formatBytes } from "../format";
import { useActiveErrorCount } from "../notifications";
import { useUpdates } from "../updates";
import { Hint } from "./Hint";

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
export const StatusBar = memo(function StatusBar() {
  const { t } = useTranslation();
  const tab = useStore(useShallow(activeTabMeta));
  const content = useStore(activeContent);
  const running = useStore((s) => s.running);
  // UTF-8 byte size of the buffer — re-encoded only when the buffer
  // itself changes, not on every cursor move or unrelated tab update.
  const bufferSize = useMemo(
    () => (content === null ? null : formatBytes(new TextEncoder().encode(content).length)),
    [content],
  );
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
  const settingsActive = useStore((s) => s.settingsActive);
  const updatePhase = useUpdates((s) => s.phase);
  const updateInfo = useUpdates((s) => s.info);
  const updateProgress = useUpdates((s) => s.progress);
  const updatePercent =
    updateProgress?.total && updateProgress.total > 0
      ? Math.min(100, Math.round((updateProgress.downloaded / updateProgress.total) * 100))
      : null;
  const showUpdate =
    updatePhase === "available" || updatePhase === "downloading" || updatePhase === "downloaded";
  const formatBindings = resolveKeymap(settings).format;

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
      ? t("status.proxyDirect")
      : proxy.mode === "manual"
        ? `${proxy.manual.host}:${proxy.manual.port}`
        : systemProxy
          ? prettyProxy(systemProxy)
          : t("status.proxySystem");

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
            {t("status.running")}
          </>
        ) : activeErrors > 0 ? (
          <>
            <IconCircleFilled size={8} className="st-dot-err" />
            {t("status.error")}
          </>
        ) : (
          <>
            <IconCircleFilled size={8} className="st-dot-ready" />
            {t("status.ready")}
          </>
        )}
      </span>

      <span className="st-spacer" />

      <span className="st-seg st-env-seg">
        <span className="st-seg-label">{t("status.environment")}</span>
        {tab && isHttp ? (
          <Hint label={t("toolbar.envHint")}>
            <Select
              className="status-env"
              aria-label={t("toolbar.envHint")}
              classNames={{ input: "status-env-input" }}
              size="xs"
              allowDeselect
              placeholder={t("status.environmentPlaceholder")}
              data={envData}
              value={tab.activeEnv}
              comboboxProps={{
                position: "top",
                middlewares: { flip: false, shift: true },
              }}
              onChange={(value) => setActiveEnv(value)}
            />
          </Hint>
        ) : (
          <span className="st-seg-dim">—</span>
        )}
      </span>

      <Hint label={t("status.proxyOpenSettings")}>
        <button
          type="button"
          className="st-seg st-seg-btn"
          aria-label={t("status.proxyOpenSettings")}
          onClick={() => useStore.getState().openSettings("proxy")}
        >
          <IconGlobe size={14} />
          <span>{t("status.proxy", { value: proxyLabel })}</span>
          <IconChevronDown size={12} />
        </button>
      </Hint>

      <span className="st-spacer" />

      {/* Editor readout (was its own row under the buffer): language ·
          cursor · encoding · size · 格式化, parked left of Online.
          Hidden with no open tab and while Settings owns the surface. */}
      {tab && !settingsActive && (
        <>
          <span className="st-seg">
            <span className="lang-chip">{displayLanguageForPath(tab.path)}</span>
            <span>
              {t("status.cursor", {
                line: cursor.line,
                column: cursor.column,
              })}
            </span>
            <span>UTF-8</span>
            <span>{bufferSize ?? ""}</span>
          </span>
          <Hint
            label={
              formatBindings.length > 0
                ? t("status.formatTitle", {
                    binding: formatBindings.map(formatBinding).join(" / "),
                  })
                : t("status.formatTitleUnbound")
            }
          >
            <button type="button" className="st-seg st-seg-btn" onClick={() => void formatter?.()}>
              <IconCode size={14} />
              {t("status.formatButton")}
            </button>
          </Hint>
        </>
      )}

      {/* Update state stays visible after the floating banner is
          dismissed; clicking opens the same details dialog. */}
      {showUpdate && (
        <Hint label={t("status.updateTitle")}>
          <button
            type="button"
            className="st-seg st-seg-btn"
            onClick={() => useUpdates.getState().openDialog()}
          >
            {updatePhase === "downloaded" ? (
              <IconCircleCheck size={14} />
            ) : updatePhase === "downloading" ? (
              <IconLoader2 size={12} className="st-spin" />
            ) : (
              <IconDownload size={14} />
            )}
            <span>
              {updatePhase === "downloaded"
                ? t("status.updateReady")
                : updatePhase === "downloading"
                  ? updatePercent != null
                    ? t("status.updateDownloading", {
                        percent: updatePercent,
                      })
                    : t("status.updateDownloadingUnknown")
                  : t("status.updateAvailable", {
                      version: updateInfo?.version ?? "?",
                    })}
            </span>
          </button>
        </Hint>
      )}

      {/* Real network state OR the simulated offline toggle — either
          one shows Offline; clicking flips the simulated flag. */}
      <Hint label={offline ? t("status.offlineDetail") : t("status.offlineHint")}>
        <button
          type="button"
          className="st-seg st-seg-btn"
          aria-label={offline ? t("status.restoreNetwork") : t("status.disconnectNetwork")}
          onClick={toggleOffline}
        >
          {online && !offline ? (
            <>
              <IconWifi size={14} />
              {t("status.online")}
            </>
          ) : (
            <>
              <IconWifiOff size={14} className="st-offline" />
              {t("status.offline")}
            </>
          )}
        </button>
      </Hint>

      <Hint label={t("status.settingsTitle")}>
        <button
          type="button"
          className="st-seg st-seg-btn"
          aria-label={t("status.settingsAria")}
          onClick={() => useStore.getState().openSettings()}
        >
          <IconSettings size={14} />
        </button>
      </Hint>
    </footer>
  );
});
