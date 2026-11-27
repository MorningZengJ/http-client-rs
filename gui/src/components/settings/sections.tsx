import { useState, type Dispatch, type SetStateAction } from "react";
import {
  Alert,
  Button,
  Group,
  NumberInput,
  SegmentedControl,
  Select,
  Switch,
  Text,
  Textarea,
  TextInput,
} from "@mantine/core";
import { IconPlugConnected } from "@tabler/icons-react";
import { api } from "../../api";
import { useStore } from "../../store";
import { SKINS } from "../../skins";
import type { AppSettings, ProxyMode, ProxySettings } from "../../types";
import { GroupCard, SettingsDivider, stField, stTextarea } from "./primitives";
import { KeyBindingInput, ProbeInstrument, SkinCard, type ProbeState } from "./widgets";

/** Everything a category panel needs; sections stay pure renders. */
export interface SectionProps {
  draft: AppSettings;
  patch: (next: Partial<AppSettings>) => void;
  patchProxy: (next: Partial<ProxySettings>) => void;
  probe: ProbeState;
  setProbe: Dispatch<SetStateAction<ProbeState>>;
  runProbe: () => Promise<void>;
}

/**
 * Clamp a numeric field into `[min, max]` when it loses focus —
 * Mantine v9 dropped `clampOnBlur`, so range validation lives here
 * (typing stays free; the value settles before it can be saved).
 */
function clampOnBlur(min: number, max: number, apply: (value: number) => void) {
  return (event: { currentTarget: { value: string } }) => {
    const parsed = Number(event.currentTarget.value);
    const value = Number.isFinite(parsed) ? Math.round(parsed) : min;
    const clamped = Math.min(max, Math.max(min, value));
    event.currentTarget.value = String(clamped);
    apply(clamped);
  };
}

/** "clear cache" control with inline feedback (pure otherwise). */
function ScriptCacheControl() {
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{ text: string; error: boolean } | null>(null);
  return (
    <Group gap="xs" wrap="nowrap">
      {message && (
        <Text size="xs" c={message.error ? "red" : "green"}>
          {message.text}
        </Text>
      )}
      <Button
        size="xs"
        variant="light"
        loading={busy}
        onClick={async () => {
          setBusy(true);
          setMessage(null);
          try {
            await api.clearScriptCache();
            setMessage({ text: "已清除", error: false });
          } catch (error) {
            setMessage({ text: String(error).slice(0, 80), error: true });
          } finally {
            setBusy(false);
          }
        }}
      >
        清除缓存
      </Button>
    </Group>
  );
}

export function GeneralSection({ draft, patch }: SectionProps) {
  return (
    <>
      <GroupCard title="时序">
        <NumberInput
          label="请求超时（秒）"
          description="单次请求的整体超时时间"
          value={draft.request_timeout_secs}
          min={1}
          max={600}
          {...stField}
          onBlur={clampOnBlur(1, 600, (value) => patch({ request_timeout_secs: value }))}
          onChange={(value) =>
            typeof value === "number" && patch({ request_timeout_secs: value })
          }
        />
        <SettingsDivider />
        <NumberInput
          label="自动保存延迟（毫秒）"
          description="输入停顿多久后自动写盘"
          value={draft.auto_save_ms}
          min={100}
          max={5000}
          step={100}
          {...stField}
          onBlur={clampOnBlur(100, 5000, (value) => patch({ auto_save_ms: value }))}
          onChange={(value) =>
            typeof value === "number" && patch({ auto_save_ms: value })
          }
        />
      </GroupCard>
      <GroupCard
        title="拦截器"
        hint="目录内 *.interceptor.js/ts 在请求前后执行；关闭后完全不加载（连解析都不发生）。"
      >
        <Switch
          classNames={{ label: "st-label" }}
          label="启用目录拦截器"
          description="受信任的本地脚本，可发起网络请求（fetch、在线模块导入）"
          checked={draft.interceptors_enabled}
          onChange={(event) => patch({ interceptors_enabled: event.currentTarget.checked })}
        />
        <SettingsDivider />
        <Group justify="space-between" wrap="nowrap">
          <div>
            <Text size="sm">脚本缓存</Text>
            <Text size="xs" c="dimmed">
              在线模块与 TS 转译结果的磁盘缓存；每天首次运行也会自动清一次
            </Text>
          </div>
          <ScriptCacheControl />
        </Group>
      </GroupCard>
    </>
  );
}

export function AppearanceSection({ draft, patch }: SectionProps) {
  const commitSkin = useStore((s) => s.commitSkin);
  return (
    <>
      <GroupCard title="皮肤" hint="点选立即生效并保存；三款皮肤共享同一布局，只换色板与质感。">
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
      </GroupCard>
      <GroupCard title="编辑器字体">
        <TextInput
          label="等宽字体"
          description="CSS font-family 写法"
          value={draft.font_family}
          {...stField}
          onChange={(event) => patch({ font_family: event.currentTarget.value })}
        />
        <NumberInput
          label="字号"
          value={draft.font_size}
          min={12}
          max={18}
          {...stField}
          onBlur={clampOnBlur(12, 18, (value) => patch({ font_size: value }))}
          onChange={(value) => typeof value === "number" && patch({ font_size: value })}
        />
      </GroupCard>
    </>
  );
}

export function EditorSection({ draft, patch }: SectionProps) {
  return (
    <GroupCard title="编辑行为">
      <Switch
        classNames={{ label: "st-label" }}
        label="补全前缀忽略大小写"
        description="输入 ge 也提示 GET、{{HO 也能提示 host"
        checked={draft.completion_ignore_case}
        onChange={(event) => patch({ completion_ignore_case: event.currentTarget.checked })}
      />
      <Switch
        classNames={{ label: "st-label" }}
        label="自动换行"
        checked={draft.word_wrap}
        onChange={(event) => patch({ word_wrap: event.currentTarget.checked })}
      />
    </GroupCard>
  );
}

export function ProxySection({
  draft,
  patchProxy,
  probe,
  setProbe,
  runProbe,
}: SectionProps) {
  return (
    <>
      <GroupCard
        title="代理模式"
        hint="自动：跟随系统代理（Windows 注册表；其他平台读环境变量）"
      >
        <SegmentedControl
          fullWidth
          className="st-segment"
          classNames={{ label: "st-segment-item" }}
          value={draft.proxy.mode}
          onChange={(value) => patchProxy({ mode: value as ProxyMode })}
          data={[
            { label: "自动（系统）", value: "system" },
            { label: "不代理", value: "direct" },
            { label: "手动", value: "manual" },
          ]}
        />
      </GroupCard>

      {draft.proxy.mode === "manual" && (
        <GroupCard title="手动服务器">
          <Group align="flex-end" gap="sm">
            <Select
              label="协议"
              data={[
                { label: "HTTP", value: "http" },
                { label: "SOCKS5", value: "socks5" },
              ]}
              value={draft.proxy.manual.protocol}
              onChange={(value) =>
                patchProxy({
                  manual: {
                    ...draft.proxy.manual,
                    protocol: value === "socks5" ? "socks5" : "http",
                  },
                })
              }
              w={110}
              {...stField}
            />
            <TextInput
              label="地址"
              value={draft.proxy.manual.host}
              {...stField}
              onChange={(event) =>
                patchProxy({
                  manual: { ...draft.proxy.manual, host: event.currentTarget.value },
                })
              }
              style={{ flex: 1 }}
            />
            <NumberInput
              label="端口"
              value={draft.proxy.manual.port}
              min={1}
              max={65535}
              {...stField}
              onBlur={clampOnBlur(1, 65535, (value) =>
                patchProxy({ manual: { ...draft.proxy.manual, port: value } }),
              )}
              onChange={(value) =>
                typeof value === "number" &&
                patchProxy({ manual: { ...draft.proxy.manual, port: value } })
              }
              w={100}
            />
          </Group>
          <Group align="flex-end" gap="sm">
            <TextInput
              label="用户名（可选）"
              value={draft.proxy.manual.username ?? ""}
              {...stField}
              onChange={(event) =>
                patchProxy({
                  manual: {
                    ...draft.proxy.manual,
                    username: event.currentTarget.value || null,
                  },
                })
              }
              style={{ flex: 1 }}
            />
            <TextInput
              label="密码（可选）"
              type="password"
              value={draft.proxy.manual.password ?? ""}
              {...stField}
              onChange={(event) =>
                patchProxy({
                  manual: {
                    ...draft.proxy.manual,
                    password: event.currentTarget.value || null,
                  },
                })
              }
              style={{ flex: 1 }}
            />
          </Group>
        </GroupCard>
      )}

      <GroupCard
        title="连接测试"
        hint="用当前配置（含未保存的修改）请求下列地址并显示延迟；地址会保存下来，下次打开时回显。"
      >
        <ProbeInstrument probe={probe} mode={draft.proxy.mode} />
        <div className="probe-row">
          <TextInput
            placeholder="https://example.com"
            aria-label="测试地址"
            value={probe.url}
            {...stField}
            style={{ flex: 1 }}
            onChange={(event) => {
              // Capture eagerly: React nulls currentTarget once the
              // handler returns, and the updater runs later.
              const url = event.currentTarget.value;
              setProbe((current) => ({ ...current, url, result: null, error: null }));
              // Keep the draft in lockstep: 保存 persists
              // draft.proxy.last_test_url, so an edit that never ran
              // through 测试连接 would otherwise be silently dropped.
              patchProxy({ last_test_url: url.trim() ? url : null });
            }}
          />
          <button
            type="button"
            className="st-probe-btn"
            disabled={probe.loading}
            onClick={() => void runProbe()}
          >
            <IconPlugConnected size={14} />
            {probe.loading ? "测试中…" : "测试连接"}
          </button>
        </div>
        {probe.error && <div className="probe-error">{probe.error}</div>}
        {probe.result && !probe.result.success && probe.result.error && (
          <div className="probe-error">{probe.result.error}</div>
        )}
      </GroupCard>
    </>
  );
}

export function SecuritySection({ draft, patch }: SectionProps) {
  return (
    <GroupCard title="证书校验">
      <Switch
        classNames={{ label: "st-label" }}
        label="信任所有证书（跳过 TLS 校验）"
        checked={draft.trust_all_certs}
        onChange={(event) => patch({ trust_all_certs: event.currentTarget.checked })}
      />
      <Alert
        className="settings-alert"
        color="red"
        variant="light"
        title="安全警告"
        classNames={{ title: "st-alert-title" }}
      >
        开启后接受任何服务器证书（含主机名不匹配），可能被中间人攻击。
        仅用于证书异常的内网环境。
      </Alert>
      <Text size="sm" c="dimmed">
        对应 CLI 的 <code>--insecure</code>；仅影响本应用发出的请求。
      </Text>
    </GroupCard>
  );
}

export function WorkspaceSection({ ignoredText, setIgnoredText }: {
  ignoredText: string;
  setIgnoredText: (value: string) => void;
}) {
  return (
    <GroupCard
      title="扫描忽略的目录"
      hint="每行一个目录名；工作区扫描时跳过同名目录，保存后立即重新扫描。"
    >
      <Textarea
        rows={6}
        value={ignoredText}
        {...stTextarea}
        onChange={(event) => setIgnoredText(event.currentTarget.value)}
      />
    </GroupCard>
  );
}

export function ShortcutsSection({ draft, patch }: SectionProps) {
  return (
    <GroupCard title="编辑器快捷键">
      <KeyBindingInput
        label="运行当前请求"
        value={draft.run_request_key}
        onChange={(binding) => patch({ run_request_key: binding })}
      />
      <KeyBindingInput
        label="运行全部请求"
        value={draft.run_all_key}
        onChange={(binding) => patch({ run_all_key: binding })}
      />
      <KeyBindingInput
        label="触发代码提示"
        value={draft.trigger_suggest_key}
        onChange={(binding) => patch({ trigger_suggest_key: binding })}
      />
      <KeyBindingInput
        label="格式化（选中或整篇）"
        value={draft.format_key}
        onChange={(binding) => patch({ format_key: binding })}
      />
      <Text size="sm" c="dimmed">
        固定键位：Ctrl+S 保存 · Ctrl+点击 跳转定义 · 中键关闭标签 ·
        行号区 ▶ 运行单请求
      </Text>
    </GroupCard>
  );
}
