"use client";

import { useEffect, useState } from "react";
import {
  type BotSubagentPresetSelection,
  fetchBotSubagentPreset,
  fetchSubagentPresets,
  type SubagentPresetOption,
  saveBotSubagentPreset,
} from "@/lib/bot-subagent-preset";
import { errMsg } from "@/lib/http";

type ReadState<T> =
  { state: "loading" } | { state: "error"; reason: string } | { state: "ok"; value: T };

interface PresetControlState {
  catalog: ReadState<SubagentPresetOption[]>;
  selection: ReadState<string | null>;
}

const loadingState = (): PresetControlState => ({
  catalog: { state: "loading" },
  selection: { state: "loading" },
});

/** Assigns one host-validated subagent preset to a bot profile. */
export function BotSubagentPresetControl({ botId }: { botId: string }) {
  const [view, setView] = useState<PresetControlState>(loadingState);
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);

  // A different bot supersedes the read: reset during render (React's
  // supported prop-change pattern) instead of in an effect, which would paint
  // one frame of the previous bot's preset.
  const [readBotId, setReadBotId] = useState(botId);
  if (readBotId !== botId) {
    setReadBotId(botId);
    setView(loadingState());
    setNotice(null);
  }

  useEffect(() => {
    let cancelled = false;
    void fetchSubagentPresets()
      .then((catalog) => {
        if (!cancelled)
          setView((current) => ({ ...current, catalog: { state: "ok", value: catalog } }));
      })
      .catch((error: unknown) => {
        if (!cancelled)
          setView((current) => ({
            ...current,
            catalog: { state: "error", reason: errMsg(error) },
          }));
      });
    void fetchBotSubagentPreset(botId)
      .then((selection) => {
        if (!cancelled) {
          setView((current) => ({
            ...current,
            selection: { state: "ok", value: selection.preset_id },
          }));
        }
      })
      .catch((error: unknown) => {
        if (!cancelled)
          setView((current) => ({
            ...current,
            selection: { state: "error", reason: errMsg(error) },
          }));
      });
    return () => {
      cancelled = true;
    };
  }, [botId]);

  const save = async () => {
    if (view.catalog.state !== "ok" || view.selection.state !== "ok" || busy) return;
    setBusy(true);
    setNotice(null);
    try {
      const saved: BotSubagentPresetSelection = await saveBotSubagentPreset(
        botId,
        view.selection.value,
      );
      setView((current) => ({
        ...current,
        selection: { state: "ok", value: saved.preset_id },
      }));
      setNotice(saved.preset_id ? `Saved ${saved.preset_id}.` : "Preset selection cleared.");
    } catch (error) {
      setNotice(`Save failed: ${errMsg(error)}`);
    } finally {
      setBusy(false);
    }
  };

  // The select's value and the "unavailable plugin" row both read the
  // selection, and the `.some()`/`.find()` callbacks cannot narrow it: read it
  // once, narrowed, so the render is type-safe without casting.
  const selectedPreset = view.selection.state === "ok" ? view.selection.value : null;

  return (
    <section
      className="rounded-xl border border-border/60 bg-muted/20 p-3 space-y-2"
      aria-labelledby="bot-preset-title"
    >
      <div>
        <h3 id="bot-preset-title" className="text-xs font-semibold">
          Subagent preset plugin
        </h3>
        <p className="text-[11px] text-muted-foreground mt-0.5">
          Selects a plugin-contributed role, prompt, and child-run budget. Host permissions remain
          authoritative.
        </p>
      </div>

      {view.catalog.state === "loading" && (
        <p className="text-[11px] text-muted-foreground">Loading the active plugin catalog…</p>
      )}
      {view.catalog.state === "error" && (
        <p role="alert" className="text-[11px] text-destructive">
          Plugin catalog unavailable: {view.catalog.reason}
        </p>
      )}
      {view.selection.state === "loading" && (
        <p className="text-[11px] text-muted-foreground">Loading this bot&apos;s saved preset…</p>
      )}
      {view.selection.state === "error" && (
        <p role="alert" className="text-[11px] text-destructive">
          Saved preset unavailable: {view.selection.reason}
        </p>
      )}
      {view.selection.state === "ok" && (
        <>
          <label className="block space-y-1">
            <span className="text-[11px] font-medium">Preset</span>
            <select
              className="w-full rounded-lg border border-border/70 bg-card px-2.5 py-2 text-xs"
              value={selectedPreset ?? ""}
              disabled={busy || view.catalog.state !== "ok"}
              onChange={(event) => {
                setView((current) => ({
                  ...current,
                  selection: { state: "ok", value: event.target.value || null },
                }));
                setNotice(null);
              }}
            >
              <option value="">No preset</option>
              {selectedPreset &&
                (view.catalog.state !== "ok" ||
                  !view.catalog.value.some((preset) => preset.id === selectedPreset)) && (
                  <option value={selectedPreset}>{selectedPreset} · unavailable plugin</option>
                )}
              {(view.catalog.state === "ok" ? view.catalog.value : []).map((preset) => (
                <option key={preset.id} value={preset.id}>
                  {preset.name} · {preset.role} · {preset.max_steps} steps
                </option>
              ))}
            </select>
          </label>
          {selectedPreset && view.catalog.state === "ok" && (
            <p className="text-[11px] text-muted-foreground">
              {view.catalog.value.find((preset) => preset.id === selectedPreset)?.description}
            </p>
          )}
          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={() => void save()}
              disabled={busy || view.catalog.state !== "ok"}
              className="rounded-lg bg-primary px-3 py-1.5 text-[11px] font-medium text-primary-foreground disabled:opacity-50"
            >
              {busy ? "Saving…" : "Save preset"}
            </button>
            {notice && (
              <output className="block text-[11px] text-muted-foreground">{notice}</output>
            )}
          </div>
        </>
      )}
    </section>
  );
}
