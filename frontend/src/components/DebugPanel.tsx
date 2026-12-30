import { useEffect, useState } from "react";

import { type DebugEntry, debugLog } from "@/lib/debug-log";

/**
 * Ink per log level.
 *
 * A level's colour is semantic, not decorative: the same level must read the
 * same wherever an entry is rendered, so it is a named map rather than a
 * nested ternary of hex literals in the row markup.
 */
const LOG_LEVEL_COLORS: Record<DebugEntry["level"], string> = {
  error: "#ff7b72",
  warn: "#e3b341",
  info: "#79c0ff",
};

/**
 * Read-only view of the bounded in-memory debug log (newest first).
 * Only mounted by `main.tsx` when the page is opened with `?debug`, so it
 * never appears in the normal UI. Entries are already redacted and
 * truncated by `lib/debug-log`.
 */
export function DebugPanel() {
  const [entries, setEntries] = useState<DebugEntry[]>(() => debugLog.recent());
  const [dismissed, setDismissed] = useState(false);

  useEffect(() => {
    return debugLog.subscribe((entry) => {
      setEntries((prev) => [entry, ...prev].slice(0, 200));
    });
  }, []);

  if (dismissed) return null;

  return (
    <div
      style={{
        position: "fixed",
        left: 0,
        right: 0,
        bottom: 0,
        zIndex: 9999,
        maxHeight: "40vh",
        overflow: "auto",
        background: "rgba(12, 12, 14, 0.96)",
        color: "#e5e5e5",
        fontFamily: "ui-monospace, monospace",
        fontSize: "12px",
        padding: "0.5rem 0.75rem",
        borderTop: "1px solid #444",
      }}
    >
      <div
        style={{ display: "flex", gap: "0.5rem", alignItems: "center", marginBottom: "0.25rem" }}
      >
        <strong>Debug log</strong>
        <span style={{ color: "#999" }}>({entries.length} entries)</span>
        <button
          type="button"
          onClick={() => {
            debugLog.clear();
            setEntries([]);
          }}
          style={{ marginLeft: "auto", padding: "0.15rem 0.5rem", cursor: "pointer" }}
        >
          Clear
        </button>
        <button
          type="button"
          onClick={() => setDismissed(true)}
          style={{ padding: "0.15rem 0.5rem", cursor: "pointer" }}
        >
          Hide
        </button>
      </div>
      {entries.length === 0 ? (
        <p style={{ margin: 0, color: "#999" }}>No debug entries yet.</p>
      ) : (
        entries.map((entry) => (
          <div key={entry.id} style={{ padding: "0.1rem 0" }}>
            <span style={{ color: "#888" }}>{new Date(entry.timestamp).toLocaleTimeString()}</span>{" "}
            <span
              style={{
                color: LOG_LEVEL_COLORS[entry.level],
                fontWeight: 600,
              }}
            >
              {entry.level}
            </span>{" "}
            <span>{entry.message}</span>
            {entry.data ? (
              <pre
                style={{ margin: "0.1rem 0 0.1rem 1rem", whiteSpace: "pre-wrap", color: "#bbb" }}
              >
                {entry.data}
              </pre>
            ) : null}
          </div>
        ))
      )}
    </div>
  );
}
