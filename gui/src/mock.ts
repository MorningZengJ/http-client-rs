/**
 * Design-review seed: open `/#mock` in dev to populate the UI with fake
 * data (list + editor + response readout) without a backend. Only runs
 * when `import.meta.env.DEV`, so it is tree-shaken from production
 * builds.
 */
import type { AppState } from "./store";
import type { RunResult } from "./types";

export function isMockRequested(): boolean {
  return import.meta.env.DEV && window.location.hash === "#mock";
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

  return {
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
        results: [result],
      },
    ],
    activePath: "C:/demo/alarms.http",
    running: false,
    error: null,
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
}
