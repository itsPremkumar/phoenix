import { useState } from "react";
import * as api from "../api";

interface LoginProps {
  onAuthenticated: () => void;
}

/**
 * The token prompt.
 *
 * It is shown when the server answers 401. The token is kept in `sessionStorage`, so it
 * lives for the browser session and not on disk, and the user can sign out from the
 * header.
 */
export function Login({ onAuthenticated }: LoginProps) {
  const [value, setValue] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const submit = async () => {
    const token = value.trim();
    if (!token) {
      return;
    }
    setBusy(true);
    api.setToken(token);
    try {
      await api.api("/api/health");
      setError(null);
      onAuthenticated();
    } catch (failure) {
      api.setToken(null);
      setError(
        failure instanceof Error
          ? `The server refused that token: ${failure.message}`
          : "The server refused that token.",
      );
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="login">
      <section className="panel">
        <h2>Sign in</h2>
        <p className="muted">
          This Phoenix instance requires an API token. Paste the token from{" "}
          <span className="mono">phoenix.toml</span> or{" "}
          <span className="mono">phoenix auth token</span>.
        </p>
        <input
          type="password"
          value={value}
          placeholder="API token"
          onChange={(event) => setValue(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Enter") {
              void submit();
            }
          }}
          style={{ width: "100%" }}
        />
        <div className="row" style={{ marginTop: 10 }}>
          <button
            type="button"
            className="primary"
            onClick={() => void submit()}
            disabled={busy || !value.trim()}
          >
            {busy ? "Checking…" : "Continue"}
          </button>
        </div>
        {error ? <p className="banner error">{error}</p> : null}
      </section>
    </div>
  );
}
