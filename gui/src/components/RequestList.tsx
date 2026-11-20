import { Badge, Stack, Text, UnstyledButton } from "@mantine/core";
import { useStore } from "../store";

const METHOD_COLORS: Record<string, string> = {
  GET: "teal",
  POST: "blue",
  PUT: "orange",
  DELETE: "red",
  PATCH: "violet",
};

export function RequestList() {
  const requests = useStore((s) => s.requests);
  const selectedIndex = useStore((s) => s.selectedIndex);
  const selectRequest = useStore((s) => s.selectRequest);
  const hasFile = useStore((s) => s.filePath !== null);

  if (!hasFile) {
    return (
      <aside className="request-list">
        <Text size="sm" c="dimmed" p="md">
          Open a .http file to get started.
        </Text>
      </aside>
    );
  }

  return (
    <aside className="request-list">
      <div className="panel-title">Requests</div>
      <Stack gap={2} p={6}>
        {requests.length === 0 && (
          <Text size="sm" c="dimmed" p="sm">
            No requests found (file may have syntax errors).
          </Text>
        )}
        {requests.map((request, i) => (
          <UnstyledButton
            key={`${request.line}-${i}`}
            className={`request-item ${i === selectedIndex ? "selected" : ""}`}
            onClick={() => selectRequest(i)}
          >
            <Badge
              size="xs"
              variant="light"
              color={METHOD_COLORS[request.method] ?? "gray"}
            >
              {request.method}
            </Badge>
            <Text size="sm" truncate className="request-name">
              {request.name ?? request.url}
            </Text>
          </UnstyledButton>
        ))}
      </Stack>
    </aside>
  );
}
