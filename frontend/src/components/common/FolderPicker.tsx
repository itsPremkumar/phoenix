"use client";

/**
 * Folder picker — the project's local folder selector.
 *
 * Server-backed, one level at a time: the Gateway lists directories ONLY
 * inside the configured `[security] workspace_roots`, so every path this
 * picker can reach is a path the agent is already allowed to work in. The
 * picker never sees outside them, and the chosen folder is validated again
 * server-side before a project saves it.
 */

import { useCallback, useEffect, useRef, useState } from "react";
import { Btn, Field, inputCls } from "@/components/ui";
import { useFocusTrap } from "@/lib/a11y";
import { type FsEntry, listWorkspaceDir, validateWorkspacePath } from "@/lib/workspace-fs";

const errText = (err: unknown) => (err instanceof Error ? err.message : String(err));

export function FolderPicker(props: {
  open: boolean;
  /** The initially navigated folder (falls back to the server's primary root). */
  startPath?: string | null;
  onClose: () => void;
  onPick: (path: string) => void;
}) {
  const [current, setCurrent] = useState<string>("");
  const [entries, setEntries] = useState<FsEntry[]>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [manual, setManual] = useState("");
  const [validation, setValidation] = useState<string | null>(null);
  const panelRef = useRef<HTMLDivElement>(null);
  // Match every other dialog: trap focus, close on Escape, restore focus.
  useFocusTrap(panelRef, props.open, props.onClose);

  const navigate = useCallback(async (path: string) => {
    setLoading(true);
    setError(null);
    try {
      const result = await listWorkspaceDir(path);
      setCurrent(result.path);
      setEntries(result.entries.filter((entry) => entry.is_dir));
    } catch (err) {
      setError(errText(err));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    if (!props.open) return;
    const startPath = props.startPath?.trim() ? props.startPath : "";
    // External read: the loader updates state only after the API answers.
    void (async () => {
      await navigate(startPath);
    })();
  }, [props.open, props.startPath, navigate]);

  if (!props.open) return null;

  const crumbs = current.split(/[\\/]/).filter(Boolean);

  return (
    <dialog
      open
      className="fixed inset-0 z-50 m-0 flex h-full w-full max-h-none max-w-none items-center justify-center border-0 bg-black/50 p-4 text-inherit"
      aria-label="Choose a folder"
    >
      <div
        ref={panelRef}
        className="w-full max-w-xl rounded-2xl border border-border bg-card elev-3 max-h-[80vh] flex flex-col overflow-hidden"
      >
        <div className="p-3 border-b border-border/60 flex items-center gap-2">
          <p className="text-sm font-bold flex-1">Choose the project&apos;s folder</p>
          <button
            type="button"
            onClick={props.onClose}
            className="rounded-lg px-2 py-1 text-xs hover:bg-muted"
            aria-label="Close folder picker"
          >
            ✕
          </button>
        </div>

        <div className="p-3 space-y-2 overflow-y-auto flex-1">
          <p className="text-[11px] text-muted-foreground break-all">{current || "—"}</p>
          {crumbs.length > 0 && (
            <button
              type="button"
              onClick={() => void navigate(current.replace(/[\\/][^\\/]+$/, ""))}
              className="text-[11px] text-primary hover:underline cursor-pointer"
            >
              ↑ Up one level
            </button>
          )}
          {error && (
            <p className="text-[11px] text-destructive" role="alert">
              {error}
            </p>
          )}
          {loading ? (
            <p className="text-[11px] text-muted-foreground py-3">Reading folders…</p>
          ) : (
            <ul className="space-y-0.5">
              {entries.map((entry) => (
                <li key={entry.name}>
                  <button
                    type="button"
                    onClick={() =>
                      void navigate(
                        current.endsWith("\\") || current.endsWith("/")
                          ? current + entry.name
                          : `${current}\\${entry.name}`,
                      )
                    }
                    className="w-full text-left text-xs px-2 py-1.5 rounded-lg hover:bg-muted/60 flex items-center gap-2 cursor-pointer"
                  >
                    <span aria-hidden="true">📁</span>
                    <span className="truncate">{entry.name}</span>
                  </button>
                </li>
              ))}
              {entries.length === 0 && (
                <li className="text-[11px] text-muted-foreground px-2 py-2">
                  No sub-folders here — you can select this folder as-is.
                </li>
              )}
            </ul>
          )}

          <Field
            label="Or type a path"
            hint="Validated against the allowed workspace roots before it is used."
          >
            <input
              value={manual || current}
              onChange={(e) => {
                setManual(e.target.value);
                setValidation(null);
              }}
              className={inputCls}
              aria-label="Folder path"
            />
          </Field>
          {validation && <p className="text-[11px] text-muted-foreground">{validation}</p>}
        </div>

        <div className="p-3 border-t border-border/60 flex items-center gap-2">
          <Btn
            variant="ghost"
            onClick={() => {
              const candidate = manual || current;
              void validateWorkspacePath(candidate)
                .then((result) => {
                  setValidation(
                    `exists: ${result.exists} · readable: ${result.readable} · writable: ${result.writable} · inside roots: ${result.inside_root}${result.read_only_mode ? " · installation is READ-ONLY" : ""}`,
                  );
                })
                .catch((err) => setValidation(errText(err)));
            }}
          >
            Check
          </Btn>
          <span className="flex-1" />
          <Btn
            onClick={() => {
              const candidate = (manual || current).trim();
              if (!candidate) return;
              props.onPick(candidate);
              setManual("");
              setValidation(null);
            }}
          >
            Select this folder
          </Btn>
        </div>
      </div>
    </dialog>
  );
}
