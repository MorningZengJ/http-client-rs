import { useStore } from "../store";

export function RequestList() {
  const requests = useStore((s) => s.requests);
  const selectedIndex = useStore((s) => s.selectedIndex);
  const selectRequest = useStore((s) => s.selectRequest);
  const hasFile = useStore((s) => s.filePath !== null);

  return (
    <aside className="request-rail">
      <div className="panel-label">Requests</div>

      {!hasFile && (
        <div className="rail-empty">
          Open a <strong>.http</strong> file to see its requests here.
        </div>
      )}

      {hasFile && requests.length === 0 && (
        <div className="rail-empty">
          No requests found. If the file looks correct, check the editor for{" "}
          <strong>errors</strong>.
        </div>
      )}

      {requests.map((request, i) => {
        const title = request.name ?? request.url;
        const sub = request.name ? request.url : "";
        return (
          <button
            key={`${request.line}-${i}`}
            type="button"
            className={`request-row method-${request.method} ${
              i === selectedIndex ? "selected" : ""
            }`}
            onClick={() => selectRequest(i)}
          >
            <span className="method-rule" aria-hidden />
            <span className="verb">{request.method}</span>
            <span className="req-name">
              <span className="title" title={title}>
                {title}
              </span>
              {sub && (
                <span className="sub" title={sub}>
                  {sub}
                </span>
              )}
            </span>
          </button>
        );
      })}
    </aside>
  );
}
