import { Trans } from "react-i18next";
import { activeTab, useStore } from "../store";

export function RequestList() {
  const tab = useStore(activeTab);
  const selectRequest = useStore((s) => s.selectRequest);

  const requests = tab?.requests ?? [];
  const selectedIndex = tab?.selectedIndex ?? null;

  return (
    <aside className="request-rail">
      {!tab && (
        <div className="rail-empty">
          <Trans
            i18nKey="requestList.openFile"
            components={{ b: <strong /> }}
          />
        </div>
      )}

      {tab?.kind === "env" && (
        <div className="rail-empty">
          <Trans
            i18nKey="requestList.envFile"
            components={{ b: <strong /> }}
          />
        </div>
      )}

      {(tab?.kind === "file" ||
        tab?.kind === "interceptor" ||
        tab?.kind === "headers") && (
        <div className="rail-empty">
          <Trans
            i18nKey="requestList.noRequests"
            components={{ b: <strong /> }}
          />
        </div>
      )}

      {tab?.kind === "http" && requests.length === 0 && (
        <div className="rail-empty">
          <Trans
            i18nKey="requestList.empty"
            components={{ b: <strong /> }}
          />
        </div>
      )}

      {tab?.kind === "http" &&
        requests.map((request, i) => {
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
