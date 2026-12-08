import type { ReactNode } from "react";
import type { ParseKeys } from "i18next";
import { Trans, useTranslation } from "react-i18next";

/** Shared empty/loading scaffold for the Request and Response rails. */
export function ExchangeEmptyState({
  running,
  icon,
  sendingKey,
  emptyKey,
}: {
  running: boolean;
  icon: ReactNode;
  sendingKey: ParseKeys;
  emptyKey: ParseKeys;
}) {
  const { t } = useTranslation();
  if (running) {
    return (
      <div className="resp-empty">
        {t(sendingKey)}
        <span className="k">…</span>
      </div>
    );
  }
  return (
    <div className="resp-empty resp-empty-center">
      <div className="resp-empty-art" aria-hidden="true">
        {icon}
      </div>
      <Trans i18nKey={emptyKey as never} components={{ k: <span className="k" /> }} />
    </div>
  );
}
