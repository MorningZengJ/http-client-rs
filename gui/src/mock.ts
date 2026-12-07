/**
 * Design-review seed: open `/#mock` in dev to populate the UI with fake
 * data (list + editor + response readout) without a backend. Loaded with a
 * dynamic import from the `isMockRequested()` branch, so production builds
 * never include it.
 */
import type { AppState } from "./store";
import { makeHistoryId } from "./history";
import { DEFAULT_EDITOR_COLORS } from "./editor/httpTheme";
import { useNotifications, type NotificationEntry } from "./notifications";
import type { AppSettings, HistoryEntry, RunResult } from "./types";

/**
 * Design-review settings snapshot. The Settings tab otherwise asks the
 * backend for the real file and falls back to the store; seeding it
 * here keeps `#mock` usable without Tauri.
 */
const mockSettings: AppSettings = {
  request_timeout_secs: 30,
  auto_save_idle_secs: 0,
  font_family: "'JetBrains Mono', ui-monospace, 'Cascadia Code', Consolas, monospace",
  font_size: 13,
  completion_ignore_case: true,
  word_wrap: true,
  trust_all_certs: false,
  interceptors_enabled: true,
  script_debug: false,
  script_timeout_secs: 30,
  script_exec_enabled: false,
  auto_check_updates: true,
  auto_download_updates: false,
  ignored_dirs: ["node_modules", "target", "dist", "build"],
  workspace_roots: [],
  import_append_position: "tail",
  keybindings: {},
  run_request_key: "ctrl+enter",
  run_all_key: "ctrl+alt+enter",
  trigger_suggest_key: "alt+/",
  format_key: "ctrl+alt+l",
  skin: "console",
  language: "en",
  proxy: {
    mode: "manual",
    manual: {
      protocol: "http",
      host: "127.0.0.1",
      port: 7890,
      username: null,
      password: null,
    },
    last_test_url: "https://example.com",
  },
  response_output: { enabled: false, dir: "", rules: [] },
  editor_colors: { ...DEFAULT_EDITOR_COLORS },
};

/** Design-review seed for the notifications panel + banner queue:
 *  error/warning/info rows across sources, including one long
 *  multi-line error (for the detail disclosure) and four banner-
 *  eligible rows so the 3-visible/queued behaviour is visible.
 *  Called from the same `#mock` branch as mockState() in App.tsx. */
export function mockNotifications(): void {
  if (window.location.hash === "#mock-empty") {
    useNotifications.setState({ entries: [], bannerIds: [] });
    return;
  }
  const now = Date.now();
  const row = (
    patch: Partial<NotificationEntry> & Pick<NotificationEntry, "level" | "title">,
    agoMs: number,
  ): NotificationEntry => ({
    id: `mock-${patch.title}-${agoMs}`,
    at: now - agoMs,
    read: false,
    expanded: false,
    ...patch,
  });
  const entries: NotificationEntry[] = [
    row(
      {
        level: "warning",
        title: "部分内容未格式化",
        detail: "第 12 行：body 不是合法 JSON；第 18 行：form body 无法解析",
        source: "Format",
      },
      5_000,
    ),
    row(
      {
        level: "error",
        title: "拦截器错误",
        detail: "interceptor auth.interceptor.js failed: ReferenceError: sig is not defined",
        source: "Run",
        read: true,
      },
      60_000,
    ),
    row(
      {
        level: "warning",
        title: "Save failed",
        detail: "alarms.http — Access is denied (os error 5)",
        source: "Save",
      },
      180_000,
    ),
    row(
      {
        level: "error",
        title: "Request failed",
        detail:
          "invalid header at C:\\demo\\2611.http:6:\n" + "expected 'Name: Value', found \"1\"",
        source: "Run",
      },
      300_000,
    ),
    row(
      {
        level: "info",
        title: "Workspace rescanned",
        detail: "4 .http files",
        source: "Scan",
        read: true,
      },
      600_000,
    ),
  ];
  // Banners are queued in arrival order (oldest first); only the first
  // MAX_VISIBLE_BANNERS render, the rest wait for a slot.
  const bannerIds = entries
    .filter((entry) => entry.level === "error" || entry.level === "warning")
    .reverse()
    .map((entry) => entry.id);
  useNotifications.setState({ entries, bannerIds });
}

export function mockState(): Partial<AppState> {
  const result: RunResult = {
    selected_environment: "dev",
    request: {
      name: "告警列表分页查询",
      method: "POST",
      url: "https://api.internal.example.com/monitor-alarms/alarm/list",
      headers: [
        ["Content-Type", "application/json"],
        ["Cookie", "sid=…"],
      ],
      body: '{\n  "pageNumber": 1,\n  "pageSize": 5\n}',
      line: 9,
      flags: {
        no_redirect: false,
        no_cookie_jar: false,
        no_auto_encoding: false,
      },
      save_targets: [],
      extract: [],
    },
    response: {
      status: 200,
      reason: "OK",
      url: "https://api.internal.example.com/monitor-alarms/alarm/list",
      headers: [
        ["content-type", "application/json; charset=utf-8"],
        ["x-request-id", "1cfa346654852606641facc5f1b7c113"],
        ["cache-control", "no-store"],
      ],
      body: Array.from(
        new TextEncoder().encode(
          JSON.stringify(
            {
              code: 0,
              message: "ok",
              data: {
                total: 128,
                list: [
                  { id: 3501, level: "CRITICAL", title: "网关 5xx 突增" },
                  { id: 3502, level: "WARNING", title: "磁盘使用率 87%" },
                ],
              },
            },
            null,
            2,
          ),
        ),
      ),
      elapsed: { secs: 0, nanos: 124_500_000 },
    },
    saved: [],
    auto_saved: null,
    logs: [
      {
        level: "log",
        message: 'seen POST {"pageNumber":1}',
        file: "C:/demo/auth.interceptor.js",
        phase: "onRequest",
      },
      {
        level: "warn",
        message: "slow response: 1.2s",
        file: "C:/demo/auth.interceptor.js",
        phase: "onResponse",
      },
    ],
  };

  // Three history rows across two files — exercises grouping, selection
  // and the decoupled Request/Response panels in #mock.
  const now = Date.now();
  const entryOf = (
    path: string,
    fileName: string,
    ranAt: number,
    patch: Partial<RunResult["request"]>,
    status = 200,
  ): HistoryEntry => {
    const request = { ...result.request, ...patch };
    const response = {
      ...result.response,
      status,
      reason: status === 200 ? "OK" : "Bad Request",
    };
    const full: RunResult = { ...result, request, response };
    return {
      id: makeHistoryId(path, request),
      path,
      fileName,
      ranAt,
      result: full,
    };
  };
  const history: HistoryEntry[] = [
    entryOf("C:/demo/alarms.http", "alarms.http", now - 5_000, {}),
    entryOf("C:/demo/alarms.http", "alarms.http", now - 60_000, {
      name: "告警统计卡",
      method: "GET",
      url: "https://api.internal.example.com/monitor-alarms/alarm/stats",
    }),
    entryOf("C:/demo/auth.http", "auth.http", now - 30_000, {
      name: "登录",
      method: "POST",
      url: "https://api.internal.example.com/auth/login",
    }),
  ];

  // One accumulated script-console entry (two requests) so #mock shows
  // the run-section layout without a backend run; entries append per
  // run in the real app.
  const scriptConsoleEntry = {
    title: "alarms.http",
    ranAt: now - 5_000,
    logs: [],
    traces: [],
    error: null,
    durationMs: null,
    runs: [
      {
        label: "定时任务",
        status: 200,
        logs: [result.logs[0]],
        traces: [],
        tests: [{ name: "status is 200", passed: true }],
      },
      {
        label: "POST https://api.internal.example.com/monitor-alarms/alarm/list",
        status: 400,
        logs: [result.logs[1]],
        traces: [],
        tests: [
          {
            name: "response schema",
            passed: false,
            message: "expected 200, got 400",
          },
        ],
      },
    ],
  };

  const state: Partial<AppState> = {
    settings: mockSettings,
    tabs: [
      {
        path: "C:/demo/alarms.http",
        fileName: "alarms.http",
        kind: "http",
        content: [
          "### 定时任务",
          "GET {{host-se}}/ringAd/job/executeJobOnName?jobName=testTask",
          "Cookie: {{cookie}}",
          "Trust-Headers: msisdn",
          "msisdn: {{msisdn}}",
          "",
          "### 告警列表分页查询",
          "POST {{host-se}}/monitor-alarms/alarm/list",
          "Cookie: {{cookie}}",
          "Content-Type: application/json",
          "",
          "{",
          '  "pageNumber": 1,',
          '  "pageSize": 5',
          "}",
          "",
          "### 告警统计卡",
          "GET {{host-se}}/monitor-alarms/alarm/stats",
          "Cookie: {{cookie}}",
          "",
        ].join("\n"),
        dirty: false,
        // Mock files never participate in disk checks; the fields only
        // satisfy the OpenTab shape.
        mergeBase: "",
        lastDiskContent: null,
        requests: [
          {
            index: 0,
            name: "定时任务",
            method: "GET",
            url: "{{host-se}}/ringAd/job/executeJobOnName?jobName=testTask",
            line: 1,
          },
          {
            index: 1,
            name: "告警列表分页查询",
            method: "POST",
            url: "{{host-se}}/monitor-alarms/alarm/list",
            line: 7,
          },
          {
            index: 2,
            name: "告警统计卡",
            method: "GET",
            url: "{{host-se}}/monitor-alarms/alarm/stats",
            line: 17,
          },
        ],
        selectedIndex: 1,
        environments: ["dev", "prod"],
        activeEnv: "dev",
        diagnostics: [],
        inheritedHeaders: [],
        results: [result],
      },
    ],
    activePath: "C:/demo/alarms.http",
    running: false,
    scriptConsole: [scriptConsoleEntry],
    scriptConsoleUnread: false,
    history,
    selectedHistoryId: history[0].id,
    workspaceRoots: ["C:/demo"],
    workspace: [
      {
        path: "C:/demo",
        name: "demo",
        is_dir: true,
        children: [
          {
            path: "C:/demo/alarms.http",
            name: "alarms.http",
            is_dir: false,
          },
          {
            path: "C:/demo/idea-examples.http",
            name: "idea-examples.http",
            is_dir: false,
          },
          {
            path: "C:/demo/http-client.env.json",
            name: "http-client.env.json",
            is_dir: false,
          },
          {
            path: "C:/demo/sub",
            name: "sub",
            is_dir: true,
            children: [
              {
                path: "C:/demo/sub/features.http",
                name: "features.http",
                is_dir: false,
              },
              {
                path: "C:/demo/sub/http-client.private.env.json",
                name: "http-client.private.env.json",
                is_dir: false,
              },
            ],
          },
        ],
      },
    ],
  };

  // `#mock-empty`: design-review seed for the "no history yet" state —
  // Exchange empty panels + idle summary, without touching real data.
  if (window.location.hash === "#mock-empty") {
    state.history = [];
    state.selectedHistoryId = null;
  }
  return state;
}
