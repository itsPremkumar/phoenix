"use client";

/**
 * Per-bot plugins panel.
 *
 * Reads and writes `GET/PUT /api/bots/{name}/settings/plugins` through
 * `lib/bot-tools-settings.ts`. The plugin catalogue is injected by the caller
 * (`availablePlugins`) because this panel does not own the installation's
 * plugin read.
 *
 * Honesty rules this panel renders:
 *
 *  - `value.enabled === null` means the Gateway did not report the list. Every
 *    row then reads "not reported" with its switch off, and the panel says in
 *    words that nothing is assumed enabled. It never paints an unreported
 *    plugin as enabled (or silently as disabled, which is a claim too).
 *  - A stored plugin the catalogue no longer lists is still shown, so a
 *    shrinking catalogue cannot hide an enabled plugin.
 *  - Save is gated on a real difference; an untouched panel never writes the
 *    unreported state back as an empty selection.
 */

import { useCallback, useEffect, useState } from "react";
import { AlertTriangle, Check, Loader2, RefreshCw, Search } from "lucide-react";

import { Btn, inputCls } from "@/components/ui";
import { pluginCatalogueFailure } from "@/lib/bot-hub-reads";
import { errMsg } from "@/lib/http";
import { type AsyncRead, settleRead } from "@/lib/use-async-read";
import {
  fetchPluginsSettings,
  mergeNames,
  reportedState,
  savePluginsSettings,
  selectionDiff,
  toggleSelection,
  type PluginsSettings,
} from "@/lib/bot-tools-settings";

type Phase =
  | { kind: "loading" }
  | { kind: "error"; reason: string }
  | { kind: "ready"; settings: PluginsSettings };

export interface PluginsPanelProps {
  /** Bot name, path-encoded by the client. */
  name: string;
  /** Plugins the installation offers, from its catalogue. */
  availablePlugins: string[];
  /** True while the installation catalogue read is still in flight. */
  catalogueLoading?: boolean;
  /**
   * The installation catalogue read's failure, or null when it answered.
   * A failed catalogue is shown as the failure it is - never as "no plugins".
   */
  catalogueError?: string | null;
}

export function PluginsPanel({
  name,
  availablePlugins,
  catalogueLoading = false,
  catalogueError = null,
}: PluginsPanelProps) {
  const [phase, setPhase] = useState<Phase>({ kind: "loading" });
  const [draft, setDraft] = useState<string[] | null>(null);
  const [search, setSearch] = useState("");
  const [saving, setSaving] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const land = useCallback((read: AsyncRead<PluginsSettings>) => {
    if (read.state === "ok") setPhase({ kind: "ready", settings: read.value });
    else if (read.state === "error") setPhase({ kind: "error", reason: read.reason });
  }, []);

  // Action-driven re-read: the loading resets belong to the event that asks
  // for them, not to the mount effect (whose initial state is already loading).
  const reload = useCallback(async () => {
    setPhase({ kind: "loading" });
    setActionError(null);
    setNotice(null);
    setDraft(null);
    await settleRead(() => fetchPluginsSettings(name), () => false, land);
  }, [name, land]);

  useEffect(() => {
    let live = true;
    void settleRead(() => fetchPluginsSettings(name), () => !live, land);
    return () => {
      live = false;
    };
  }, [name, land]);

  const query = search.trim().toLowerCase();

  if (phase.kind === "loading") {
    return (
      <output className="block rounded-xl border border-border/60 bg-card/40 p-4" data-panel="plugins">
        <h2 className="mb-2 text-xs font-semibold uppercase tracking-wide text-muted-foreground">Plugins</h2>
        <p className="text-sm text-muted-foreground">Loading the plugin settings…</p>
      </output>
    );
  }

  if (phase.kind === "error") {
    return (
      <section
        className="rounded-xl border border-destructive/40 bg-destructive/5 p-4"
        role="alert"
        data-panel="plugins"
      >
        <h2 className="mb-2 text-xs font-semibold uppercase tracking-wide text-muted-foreground">Plugins</h2>
        <p className="flex items-start gap-2 text-sm text-destructive">
          <AlertTriangle className="mt-0.5 size-3.5 shrink-0" />
          <span>
            <span className="font-medium">Could not load the plugin settings.</span> The gateway said:{" "}
            <span className="font-mono text-xs">{phase.reason}</span>
          </span>
        </p>
        <Btn variant="ghost" className="mt-3" onClick={() => void reload()}>
          <RefreshCw className="size-3" /> Retry
        </Btn>
      </section>
    );
  }

  const settings = phase.settings;
  const baseline = settings.value.enabled;
  const selected = draft ?? baseline;
  const dirty = selectionDiff(baseline, selected).changed;
  const names = mergeNames(availablePlugins, baseline);
  const filtered = names.filter((plugin) => !query || plugin.toLowerCase().includes(query));

  const save = async () => {
    if (saving || !dirty) return;
    setSaving(true);
    setActionError(null);
    setNotice(null);
    try {
      const saved = await savePluginsSettings(name, { enabled: selected }, settings.version);
      setDraft(null);
      // A PUT answer that omitted the list we just wrote is not evidence the
      // list is gone: re-read rather than render "not reported" over a save.
      const next = selected !== null && saved.value.enabled === null ? await fetchPluginsSettings(name) : saved;
      setPhase({ kind: "ready", settings: next });
      setNotice("Saved. The Gateway's stored answer is shown above.");
    } catch (err) {
      setActionError(errMsg(err));
    } finally {
      setSaving(false);
    }
  };

  return (
    <section className="space-y-4 rounded-xl border border-border/60 bg-card/40 p-4" data-panel="plugins">
      <header className="flex flex-wrap items-start justify-between gap-2">
        <div>
          <h2 className="text-xs font-semibold uppercase tracking-wide text-muted-foreground">Plugins</h2>
          <p className="mt-0.5 text-xs text-muted-foreground">
            Plugins this bot may use. A plugin the Gateway did not report is never assumed enabled.
          </p>
        </div>
        <Btn variant="ghost" onClick={() => void reload()} disabled={saving}>
          <RefreshCw className="size-3" /> Refresh
        </Btn>
      </header>

      {baseline === null && (
        <p className="rounded-lg border border-agent-status-attention/40 bg-agent-status-attention/10 px-3 py-2 text-xs text-agent-status-attention">
          The Gateway did not report this bot&apos;s plugins. Every row below reads{" "}
          <span className="font-medium">not reported</span> and none is assumed enabled.
        </p>
      )}

      {catalogueLoading && (
        <p className="text-xs text-muted-foreground">Reading the installation&apos;s plugin catalogue…</p>
      )}

      {catalogueError !== null && (
        <p
          role="alert"
          className="rounded-lg border border-destructive/40 bg-destructive/5 px-3 py-2 text-xs text-destructive"
        >
          {pluginCatalogueFailure(catalogueError)}
        </p>
      )}

      <div className="relative">
        <Search className="absolute left-2.5 top-1/2 size-3.5 -translate-y-1/2 text-muted-foreground" />
        <input
          value={search}
          onChange={(e) => setSearch(e.target.value)}
          placeholder="Search plugins…"
          className={`${inputCls} pl-8`}
          aria-label="Search plugins"
        />
      </div>

      {names.length === 0 ? (
        <p className="text-xs italic text-muted-foreground">
          {catalogueLoading
            ? "The catalogue has not answered yet, so no plugin is offered."
            : catalogueError !== null
              ? "No plugin name is available: the catalogue read failed above."
              : "The installation's plugin catalogue offers no plugins."}
        </p>
      ) : filtered.length === 0 ? (
        <p className="text-xs italic text-muted-foreground">Nothing matches “{search.trim()}”.</p>
      ) : (
        <ul className="space-y-1">
          {filtered.map((plugin) => {
            const state = reportedState(baseline, plugin);
            const checked = selected?.includes(plugin) ?? false;
            return (
              <li key={plugin} className="flex items-center gap-2 rounded-lg border border-border/50 px-2.5 py-1.5">
                <button
                  type="button"
                  role="switch"
                  aria-checked={checked}
                  aria-label={`${checked ? "Disable" : "Enable"} plugin ${plugin}`}
                  disabled={saving}
                  onClick={() => {
                    setNotice(null);
                    setActionError(null);
                    setDraft(toggleSelection(selected, plugin, !checked));
                  }}
                  className={`relative h-5 w-9 shrink-0 rounded-full transition-colors ${
                    checked ? "bg-primary" : "bg-muted"
                  } disabled:opacity-40`}
                >
                  <span
                    className={`absolute top-0.5 size-4 rounded-full bg-white shadow transition-all ${
                      checked ? "left-[18px]" : "left-0.5"
                    }`}
                  />
                </button>
                <span className="min-w-0 flex-1 truncate font-mono text-xs">{plugin}</span>
                <span
                  className={`shrink-0 rounded-full border px-1.5 py-0.5 text-xs ${
                    state === "enabled"
                      ? "border-agent-status-online/40 bg-agent-status-online/10 text-agent-status-online"
                      : state === "disabled"
                        ? "border-border/60 bg-muted/30 text-muted-foreground"
                        : "border-agent-status-attention/40 bg-agent-status-attention/10 text-agent-status-attention"
                  }`}
                >
                  {state}
                </span>
              </li>
            );
          })}
        </ul>
      )}

      <div className="flex flex-wrap items-center gap-2 border-t border-border/50 pt-3">
        <Btn onClick={() => void save()} disabled={!dirty || saving}>
          {saving ? <Loader2 className="size-3.5 animate-spin" /> : <Check className="size-3.5" />}
          {saving ? "Saving" : "Save changes"}
        </Btn>
        <span className="text-xs text-muted-foreground">
          {dirty ? "Your changes replace the stored selection." : "No changes to save."}
        </span>
      </div>

      <p className="text-xs text-muted-foreground">
        Version {settings.version ?? "not reported"} · updated {settings.updated_at ?? "not reported"}
      </p>

      {actionError && (
        <div
          className="rounded-lg border border-destructive/40 bg-destructive/5 p-2.5 text-xs text-destructive"
          role="alert"
        >
          {actionError}
        </div>
      )}
      {notice && (
        <output className="block rounded-lg border border-border/60 bg-muted/30 p-2.5 text-xs text-muted-foreground">
          {notice}
        </output>
      )}
    </section>
  );
}
