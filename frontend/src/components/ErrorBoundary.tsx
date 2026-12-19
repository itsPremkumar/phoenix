import React from "react";

interface Props {
  children: React.ReactNode;
  fallback?: React.ReactNode;
  resetKey?: unknown;
  label?: string;
}

interface State {
  hasError: boolean;
  error: Error | null;
}

/**
 * Top-level error boundary so a single component failure cannot blank the
 * whole operator UI. Shows a minimal recovery screen instead of a white page.
 *
 * `resetKey` resets the error state when it changes (e.g. when the active
 * workspace view changes), so a transient failure does not stick.
 */
export class ErrorBoundary extends React.Component<Props, State> {
  constructor(props: Props) {
    super(props);
    this.state = { hasError: false, error: null };
  }

  static getDerivedStateFromError(error: Error): State {
    return { hasError: true, error };
  }

  override componentDidUpdate(prevProps: Props) {
    if (this.state.hasError && prevProps.resetKey !== this.props.resetKey) {
      this.setState({ hasError: false, error: null });
    }
  }

  override componentDidCatch(error: Error, info: React.ErrorInfo) {
    // eslint-disable-next-line no-console
    console.error(`Phoenix UI error${this.props.label ? ` (${this.props.label})` : ""}:`, error, info.componentStack);
  }

  override render() {
    if (this.state.hasError) {
      return (
        this.props.fallback ?? (
          <div style={{ padding: "2rem", fontFamily: "system-ui, sans-serif" }}>
            <h1>Something went wrong{this.props.label ? `: ${this.props.label}` : ""}</h1>
            <p style={{ color: "#666" }}>
              {this.state.error?.message ?? "An unexpected error occurred."}
            </p>
            <button
              type="button"
              onClick={() => window.location.reload()}
              style={{ marginTop: "1rem", padding: "0.5rem 1rem", cursor: "pointer" }}
            >
              Reload
            </button>
          </div>
        )
      );
    }
    return this.props.children;
  }
}

export default ErrorBoundary;