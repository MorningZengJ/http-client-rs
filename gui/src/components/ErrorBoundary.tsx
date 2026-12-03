import { Component, type ReactNode } from "react";
import { useTranslation } from "react-i18next";

interface Props {
  children: ReactNode;
  /** Rendered instead of `children` after a render error. */
  fallback: (error: Error) => ReactNode;
}

interface State {
  error: Error | null;
}

/**
 * Minimal React error boundary: a crashing subtree renders `fallback`
 * instead of unmounting the whole app. Use with a `key` tied to the
 * subtree's open state so a retry remounts (and resets) the boundary.
 */
export class ErrorBoundary extends Component<Props, State> {
  override state: State = { error: null };

  static getDerivedStateFromError(error: Error): State {
    return { error };
  }

  override componentDidCatch(error: Error): void {
    console.error("component render failed:", error);
  }

  override render(): ReactNode {
    if (this.state.error) return this.props.fallback(this.state.error);
    return this.props.children;
  }
}

/** Shared fallback chrome for a crashed editor, tool panel, or dialog. */
export function BoundaryFallback({ error }: { error: Error }) {
  const { t } = useTranslation();
  return (
    <div className="settings-error" role="alert">
      <div>{t("app.errorBoundaryTitle", { error: String(error) })}</div>
      <div className="hint">{t("app.errorBoundaryHint")}</div>
    </div>
  );
}
