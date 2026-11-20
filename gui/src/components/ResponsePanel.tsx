import { Badge, Code, Group, ScrollArea, Stack, Text, Collapse } from "@mantine/core";
import { useState } from "react";
import { useStore } from "../store";
import type { RunResult } from "../types";

function formatElapsed(elapsed: { secs: number; nanos: number }): string {
  const ms = elapsed.secs * 1000 + elapsed.nanos / 1_000_000;
  return ms < 1000 ? `${Math.round(ms)}ms` : `${(ms / 1000).toFixed(2)}s`;
}

function statusColor(status: number): string {
  if (status >= 200 && status < 300) return "teal";
  if (status >= 300 && status < 400) return "cyan";
  if (status >= 400 && status < 500) return "yellow";
  return "red";
}

function decodeBody(body: number[]): string {
  const text = new TextDecoder().decode(new Uint8Array(body));
  try {
    return JSON.stringify(JSON.parse(text), null, 2);
  } catch {
    return text;
  }
}

function ResultCard({ result }: { result: RunResult }) {
  const [headersOpen, setHeadersOpen] = useState(false);
  const { response, request, saved } = result;

  return (
    <div className="result-card">
      <Group gap="xs" wrap="nowrap" justify="space-between">
        <Group gap="xs" wrap="nowrap">
          <Badge color={statusColor(response.status)} variant="filled" size="sm">
            {response.status} {response.reason}
          </Badge>
          <Text size="xs" c="dimmed">
            {formatElapsed(response.elapsed)}
          </Text>
        </Group>
        <Text size="xs" c="dimmed" truncate title={response.url}>
          {request.method} {request.name ?? ""}
        </Text>
      </Group>

      <Text size="xs" c="dimmed" truncate title={response.url}>
        {response.url}
      </Text>

      <Group gap="xs">
        <Text
          size="xs"
          className="link-like"
          onClick={() => setHeadersOpen((v) => !v)}
        >
          {headersOpen ? "Hide headers" : `Headers (${response.headers.length})`}
        </Text>
        {saved.map((file) => (
          <Text key={file.path} size="xs" c="dimmed">
            {file.written ? "saved:" : "kept:"} {file.path}
          </Text>
        ))}
      </Group>
      <Collapse expanded={headersOpen}>
        <ScrollArea.Autosize mah={160} className="headers-block">
          {response.headers.map(([name, value]) => (
            <div key={name} className="header-row">
              <Text size="xs" component="span" className="header-name">
                {name}:
              </Text>
              <Text size="xs" component="span" className="header-value">
                {value}
              </Text>
            </div>
          ))}
        </ScrollArea.Autosize>
      </Collapse>

      <ScrollArea.Autosize mah={420} className="body-block">
        <Code block className="body-code">
          {decodeBody(response.body)}
        </Code>
      </ScrollArea.Autosize>
    </div>
  );
}

export function ResponsePanel() {
  const results = useStore((s) => s.results);
  const running = useStore((s) => s.running);

  return (
    <aside className="response-panel">
      <div className="panel-title">Response</div>
      <ScrollArea.Autosize className="response-scroll" mah="100%">
        <Stack gap="sm" p="sm">
          {running && (
            <Text size="sm" c="dimmed">
              Running…
            </Text>
          )}
          {!running && results.length === 0 && (
            <Text size="sm" c="dimmed">
              Run a request to see its response here.
            </Text>
          )}
          {results.map((result, i) => (
            <ResultCard key={i} result={result} />
          ))}
        </Stack>
      </ScrollArea.Autosize>
    </aside>
  );
}
