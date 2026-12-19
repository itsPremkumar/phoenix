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
  /** The `resetKey` the current error state belongs to. */
  resetKey: unknown;
}

/**
 * Top-level error boundary so a single component failure cannot blank the
 * whole operator UI. Shows a minimal recovery screen instead of a white page.
 *
 * `resetKey` resets the error state when it changes (e.g. when the active
 * workspace view changes), so a transient failure does not stick. The reset is
 * derived in `getDerivedStateFromProps` - the documented place for state that
 * depends on props - rather than a `componentDidUpdate` that renders the stale
 * error once more and then calls `setState`.
 */
export class ErrorBoundary extends React.Component<Props, State> {
  constructor(props: Props) {
    super(props);
    this.state = { hasError: false, error: null, resetKey: props.resetKey };
  }

  static getDerivedStateFromError(error: Error): Partial<State> {
    return { hasError: true, error };
  }

  static getDerivedStateFromProps(props: Props, state: State): Partial<State> | null {
    if (state.resetKey !== props.resetKey) {
      return { hasError: false, error: null, resetKey: props.resetKey };
    }
    return null;
  }

  override componentDidCatch(error: Error, info: React.ErrorInfo) {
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