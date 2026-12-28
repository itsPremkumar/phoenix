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

import { useState } from "react";

import { pluginCatalogueFailure } from "@/lib/bot-hub-reads";
import { errMsg } from "@/lib/http";
import {
  fetchPluginsSettings,
  mergeNames,
  savePluginsSettings,
  selectionDiff,
  toggleSelection,
  type PluginsSettings,
} from "@/lib/bot-tools-settings";
import {
  SelectionRows,
  SelectionSaveBar,
  SettingsActionMessages,
  SettingsPanelError,
  SettingsPanelHeader,
  SettingsPanelLoading,
  SettingsSearchInput,
  useSettingsPanelResource,
} from "./settings-panel-shared";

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
  const [draft, setDraft] = useState<string[] | null>(null);
  const [search, setSearch] = useState("");
  const [saving, setSaving] = useState(false);
  const { phase, setPhase, actionError, setActionError, notice, setNotice, reload } =
    useSettingsPanelResource<PluginsSettings>({
      name,
      load: fetchPluginsSettings,
      resetDrafts: () => setDraft(null),
    });

  const query = search.trim().toLowerCase();

  if (phase.kind === "loading") {
    return <SettingsPanelLoading title="Plugins" message="Loading the plugin settings…" panel="plugins" />;
  }

  if (phase.kind === "error") {
    return (
      <SettingsPanelError
        title="Plugins"
        errorTitle="Could not load the plugin settings."
        reason={phase.reason}
        panel="plugins"
        onRetry={() => void reload()}
      />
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
      <SettingsPanelHeader
        title="Plugins"
        description="Plugins this bot may use. A plugin the Gateway did not report is never assumed enabled."
        onRefresh={() => void reload()}
        refreshDisabled={saving}
      />

      {baseline === null && (
        <p className="rounded-lg border border-agent-status-attention/40 bg-agent-status-attention/10 px-3 py-2 text-xs text-agent-status-attention">
          The Gateway did not report this bot&apos;s plugins. Every row below reads{" "}
          <span className="font-medium">not reported</span> and none is assumed enabled.
        </p>
      )}

      {catalogueLoading && (
        <p className="text-xs text-muted-foreground">Reading the installation&apos;s plugin catalogueâ€¦</p>
      )}

      {catalogueError !== null && (
        <p
          role="alert"
          className="rounded-lg border border-destructive/40 bg-destructive/5 px-3 py-2 text-xs text-destructive"
        >
          {pluginCatalogueFailure(catalogueError)}
        </p>
      )}

      <SettingsSearchInput
        value={search}
        onChange={setSearch}
        placeholder="Search plugins…"
        ariaLabel="Search plugins"
      />

      {names.length === 0 ? (
        <p className="text-xs italic text-muted-foreground">
          {catalogueLoading
            ? "The catalogue has not answered yet, so no plugin is offered."
            : catalogueError !== null
              ? "No plugin name is available: the catalogue read failed above."
              : "The installation's plugin catalogue offers no plugins."}
        </p>
      ) : filtered.length === 0 ? (
        <p className="text-xs italic text-muted-foreground">Nothing matches â€œ{search.trim()}â€.</p>
      ) : (
        <SelectionRows
          items={filtered}
          reported={baseline}
          selected={selected}
          disabled={saving}
          ariaLabel={(plugin, checked) => `${checked ? "Disable" : "Enable"} plugin ${plugin}`}
          onToggle={(plugin, enabled) => {
            setNotice(null);
            setActionError(null);
            setDraft(toggleSelection(selected, plugin, enabled));
          }}
        />
      )}

      <SelectionSaveBar dirty={dirty} saving={saving} onSave={() => void save()} />

      <p className="text-xs text-muted-foreground">
        Version {settings.version ?? "not reported"} Â· updated {settings.updated_at ?? "not reported"}
      </p>

      <SettingsActionMessages actionError={actionError} notice={notice} />
    </section>
  );
}
