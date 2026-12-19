"use client";

/**
 * Per-bot Providers & Keys.
 *
 * This panel edits *routing*, not credentials: the routing order, the fallback
 * list and the provider ids that make up the credential pools. The keys
 * themselves live in the operator's Settings surface and are never displayed
 * or accepted here. The account list is read-only and says "key not shown" on
 * every row, because the server redacts secrets and this panel must not imply
 * it could reveal one.
 *
 * Honesty rules:
 *   - a list the Gateway did not report is `null` and renders "not reported",
 *     never an empty editor that claims the bot routes nowhere;
 *   - a save sends only the fields the draft actually knows, so an unreported
 *     field is not erased by an accidental `[]`;
 *   - a rejected save shows the Gateway's own reason.
 */

import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { AlertTriangle, ArrowDown, ArrowUp, KeyRound, Loader2, Plus, Save, Trash2 } from "lucide-react";

import Link from "@/components/Link";
import { Btn, inputCls } from "@/components/ui";
import {
  addProviderId,
  addUniqueString,
  fetchBotProviderSettings,
  moveEntry,
  providerAccounts,
  providerSettingsDraft,
  providerSettingsEqual,
  providerSettingsPayload,
  providerSettingsReported,
  removeAt,
  saveBotProviderSettings,
  type ProviderEntry,
  type ProviderSettings,
  type ProviderSettingsDraft,
} from "@/lib/bot-access-settings";
import { errMsg } from "@/lib/http";
import { type AsyncRead, settleRead } from "@/lib/use-async-read";
import { workspaceViewUrl } from "@/lib/workspace-view";

type Phase = { kind: "loading" } | { kind: "error"; reason: string } | { kind: "ready" };

/** One ordered row: label, move up/down, remove. */
function OrderedRows<T>({
  items,
  render,
  onChange,
  disabled,
  emptyText,
  getKey,
}: {
  items: T[];
  render: (item: T, index: number) => ReactNode;
  onChange: (next: T[]) => void;
  disabled?: boolean;
  emptyText: string;
  getKey: (item: T) => string;
}) {
  if (!items.length) return <p className="text-xs italic text-muted-foreground">{emptyText}</p>;
  return (
    <ul className="space-y-1.5">
      {items.map((item, index) => (
        <li key={getKey(item)} className="flex items-center gap-1.5">
          <span className="w-5 shrink-0 text-right text-xs text-muted-foreground">{index + 1}</span>
          <span className="min-w-0 flex-1">{render(item, index)}</span>
          <button
            type="button"
            className="rounded-lg border border-border/60 px-1.5 py-1.5 text-muted-foreground hover:bg-muted/40 disabled:opacity-30"
            disabled={disabled || index === 0}
            onClick={() => onChange(moveEntry(items, index, -1))}
            title="Move up"
            aria-label={`Move item ${index + 1} up`}
          >
            <ArrowUp className="size-3" />
          </button>
          <button
            type="button"
            className="rounded-lg border border-border/60 px-1.5 py-1.5 text-muted-foreground hover:bg-muted/40 disabled:opacity-30"
            disabled={disabled || index === items.length - 1}
            onClick={() => onChange(moveEntry(items, index, 1))}
            title="Move down"
            aria-label={`Move item ${index + 1} down`}
          >
            <ArrowDown className="size-3" />
          </button>
          <button
            type="button"
            className="rounded-lg border border-border/60 px-1.5 py-1.5 text-destructive hover:bg-destructive/10 disabled:opacity-30"
            disabled={disabled}
            onClick={() => onChange(removeAt(items, index))}
            title="Remove"
            aria-label={`Remove item ${index + 1}`}
          >
            <Trash2 className="size-3" />
          </button>
        </li>
      ))}
    </ul>
  );
}

/** A provider-id input plus Add; a duplicate is refused before the click. */
function AddProviderRow({
  value,
  onChange,
  onAdd,
  existing,
  placeholder,
  disabled,
}: {
  value: string;
  onChange: (next: string) => void;
  onAdd: () => void;
  existing: readonly ProviderEntry[];
  placeholder: string;
  disabled?: boolean;
}) {
  const trimmed = value.trim();
  const duplicate = trimmed !== "" && existing.some((entry) => entry.id === trimmed);
  return (
    <div className="flex items-center gap-1.5">
      <input
        className={inputCls}
        value={value}
        onChange={(event) => onChange(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === "Enter") {
            event.preventDefault();
            if (!duplicate) onAdd();
          }
        }}
        placeholder={placeholder}
        aria-label={placeholder}
        disabled={disabled}
      />
      <Btn
        variant="ghost"
        onClick={onAdd}
        disabled={disabled || trimmed === "" || duplicate}
        title={duplicate ? "That provider id is already in the list." : undefined}
      >
        <Plus className="size-3" /> Add
      </Btn>
    </div>
  );
}

export function ProvidersKeysPanel({ name }: { name: string }) {
  const [phase, setPhase] = useState<Phase>({ kind: "loading" });
  const [settings, setSettings] = useState<ProviderSettings | null>(null);
  const [saved, setSaved] = useState<ProviderSettingsDraft | null>(null);
  const [draft, setDraft] = useState<ProviderSettingsDraft | null>(null);
  const [routingInput, setRoutingInput] = useState("");
  const [fallbackInput, setFallbackInput] = useState("");
  const [poolInput, setPoolInput] = useState("");
  const [saving, setSaving] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const generation = useRef(0);

  const land = useCallback((read: AsyncRead<ProviderSettings>) => {
    if (read.state === "ok") {
      const next = read.value;
      setSettings(next);
      const base = providerSettingsDraft(next);
      setSaved(base);
      setDraft(base);
      setPhase({ kind: "ready" });
    } else if (read.state === "error") {
      setPhase({ kind: "error", reason: read.reason });
    }
  }, []);

  // Action-driven re-read: the loading resets belong to the event that asks
  // for them, not to the mount effect (whose initial state is already loading).
  const reload = useCallback(async () => {
    const token = ++generation.current;
    setPhase({ kind: "loading" });
    setActionError(null);
    setNotice(null);
    await settleRead(
      () => fetchBotProviderSettings(name),
      () => generation.current !== token,
      land,
    );
  }, [name, land]);

  useEffect(() => {
    let live = true;
    const token = ++generation.current;
    void settleRead(
      () => fetchBotProviderSettings(name),
      () => !live || generation.current !== token,
      land,
    );
    return () => {
      live = false;
    };
  }, [name, land]);

  const dirty = saved !== null && draft !== null && !providerSettingsEqual(saved, draft);

  const update = (patch: Partial<ProviderSettingsDraft>) => {
    setNotice(null);
    setActionError(null);
    setDraft((current) => (current === null ? current : { ...current, ...patch }));
  };

  const save = async () => {
    if (!draft || !dirty || saving) return;
    setSaving(true);
    setActionError(null);
    setNotice(null);
    try {
      let next = await saveBotProviderSettings(name, providerSettingsPayload(draft));
      // A PUT that answers without a value says nothing about what was stored;
      // re-read rather than painting the draft as if the server confirmed it.
      if (!providerSettingsReported(next)) next = await fetchBotProviderSettings(name);
      setSettings(next);
      const base = providerSettingsDraft(next);
      setSaved(base);
      setDraft(base);
      setNotice("Saved. The Gateway's answer is shown above.");
    } catch (err) {
      setActionError(errMsg(err));
    } finally {
      setSaving(false);
    }
  };

  if (phase.kind === "loading") {
    return (
      <output className="flex items-center gap-1.5 text-sm text-muted-foreground">
        <Loader2 className="size-3.5 animate-spin" /> Loading providers…
      </output>
    );
  }

  if (phase.kind === "error") {
    return (
      <div className="rounded-lg border border-destructive/40 bg-destructive/5 p-3 text-xs" role="alert">
        <p className="flex items-center gap-1.5 font-medium text-destructive">
          <AlertTriangle className="size-3.5" /> Could not load this bot&apos;s providers.
        </p>
        <p className="mt-1 font-mono text-xs text-muted-foreground">{phase.reason}</p>
        <Btn variant="ghost" className="mt-2" onClick={() => void reload()}>
          Try again
        </Btn>
      </div>
    );
  }

  if (!settings || !saved || !draft) return null;

  const accounts = providerAccounts(settings);

  return (
    <div className="space-y-3" data-panel="providers-keys">
      <div className="rounded-lg border border-border/60 bg-muted/20 p-3">
        <p className="flex items-center gap-1.5 text-xs font-medium">
          <KeyRound className="size-3.5" /> Provider accounts
          <span className="font-normal text-muted-foreground">(read-only)</span>
        </p>
        {accounts.length === 0 ? (
          <p className="mt-1 text-xs italic text-muted-foreground">
            The Gateway reported no provider accounts.
          </p>
        ) : (
          <ul className="mt-2 space-y-1">
            {accounts.map((account) => (
              <li
                key={account.id}
                className="flex flex-wrap items-center gap-2 rounded-md border border-border/50 bg-card/40 px-2 py-1.5"
              >
                <span className="min-w-0 flex-1 truncate font-mono text-xs">{account.id}</span>
                {account.status ? (
                  <span className="rounded-full border border-border/60 bg-muted/40 px-1.5 py-0.5 text-xs">
                    {account.status}
                  </span>
                ) : (
                  <span className="text-xs italic text-muted-foreground">status not reported</span>
                )}
                <span className="text-xs text-muted-foreground" title="The server redacts credentials; this panel never receives them.">
                  key not shown
                </span>
              </li>
            ))}
          </ul>
        )}
        <p className="mt-2 text-xs leading-relaxed text-muted-foreground">
          Keys are managed by the operator and are never shown here.{" "}
          <Link href={workspaceViewUrl("settings")} className="underline hover:text-foreground">
            Open Settings
          </Link>{" "}
          to manage provider credentials.
        </p>
      </div>

      <div className="rounded-lg border border-border/60 p-3">
        <p className="text-xs font-medium">Routing order</p>
        <p className="mt-0.5 text-xs text-muted-foreground">
          Providers are tried in this order. Reorder with the arrows; the Gateway resolves the rest.
        </p>
        {draft.routing === null ? (
          <p className="mt-2 text-xs italic text-muted-foreground">
            Routing order not reported by the Gateway.
          </p>
        ) : null}
        <div className="mt-2">
          <OrderedRows
            items={draft.routing ?? []}
            disabled={saving}
            emptyText="No routing entries."
            render={(entry) =>
              entry.id ? (
                <span className="block truncate rounded-lg border border-border/60 bg-muted/20 px-2 py-1.5 font-mono text-xs">
                  {entry.id}
                </span>
              ) : (
                <span className="block truncate rounded-lg border border-border/60 bg-muted/20 px-2 py-1.5 font-mono text-xs italic text-muted-foreground">
                  (unnamed entry)
                </span>
              )
            }
            onChange={(next) => update({ routing: next })}
            getKey={(entry) => entry.id || JSON.stringify(entry.raw)}
          />
        </div>
        <div className="mt-2">
          <AddProviderRow
            value={routingInput}
            onChange={setRoutingInput}
            onAdd={() => {
              update({ routing: addProviderId(draft.routing ?? [], routingInput) });
              setRoutingInput("");
            }}
            existing={draft.routing ?? []}
            placeholder="provider id"
            disabled={saving}
          />
        </div>
      </div>

      <div className="rounded-lg border border-border/60 p-3">
        <p className="text-xs font-medium">Fallbacks</p>
        <p className="mt-0.5 text-xs text-muted-foreground">
          Tried after the routing order when every routed provider fails.
        </p>
        {draft.fallbacks === null ? (
          <p className="mt-2 text-xs italic text-muted-foreground">
            Fallbacks not reported by the Gateway.
          </p>
        ) : null}
        <div className="mt-2">
          <OrderedRows
            items={draft.fallbacks ?? []}
            disabled={saving}
            emptyText="No fallbacks."
            render={(id) => (
              <span className="block truncate rounded-lg border border-border/60 bg-muted/20 px-2 py-1.5 font-mono text-xs">
                {id}
              </span>
            )}
            onChange={(next) => update({ fallbacks: next })}
            getKey={(id) => id}
          />
        </div>
        <div className="mt-2 flex items-center gap-1.5">
          <input
            className={inputCls}
            value={fallbackInput}
            onChange={(event) => setFallbackInput(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Enter") {
                event.preventDefault();
                if (fallbackInput.trim() && !(draft.fallbacks ?? []).includes(fallbackInput.trim())) {
                  update({ fallbacks: addUniqueString(draft.fallbacks ?? [], fallbackInput) });
                  setFallbackInput("");
                }
              }
            }}
            placeholder="fallback provider id"
            aria-label="fallback provider id"
            disabled={saving}
          />
          <Btn
            variant="ghost"
            disabled={saving || !fallbackInput.trim() || (draft.fallbacks ?? []).includes(fallbackInput.trim())}
            onClick={() => {
              update({ fallbacks: addUniqueString(draft.fallbacks ?? [], fallbackInput) });
              setFallbackInput("");
            }}
          >
            <Plus className="size-3" /> Add
          </Btn>
        </div>
      </div>

      <div className="rounded-lg border border-border/60 p-3">
        <p className="text-xs font-medium">Credential pools</p>
        <p className="mt-0.5 text-xs text-muted-foreground">
          Provider ids whose credentials share a pool. Keys are managed by the operator; only ids are editable here.
        </p>
        {draft.pools === null ? (
          <p className="mt-2 text-xs italic text-muted-foreground">
            Credential pools not reported by the Gateway.
          </p>
        ) : null}
        <div className="mt-2">
          <OrderedRows
            items={draft.pools ?? []}
            disabled={saving}
            emptyText="No credential pools."
            render={(entry) => (
              <span className="block truncate rounded-lg border border-border/60 bg-muted/20 px-2 py-1.5 font-mono text-xs">
                {entry.id || <span className="italic text-muted-foreground">(unnamed entry)</span>}
              </span>
            )}
            onChange={(next) => update({ pools: next })}
            getKey={(entry) => entry.id || JSON.stringify(entry.raw)}
          />
        </div>
        <div className="mt-2">
          <AddProviderRow
            value={poolInput}
            onChange={setPoolInput}
            onAdd={() => {
              update({ pools: addProviderId(draft.pools ?? [], poolInput) });
              setPoolInput("");
            }}
            existing={draft.pools ?? []}
            placeholder="pool provider id"
            disabled={saving}
          />
        </div>
      </div>

      <div className="flex flex-wrap items-center gap-2">
        <Btn onClick={() => void save()} disabled={!dirty || saving} title={dirty ? undefined : "No changes to save."}>
          {saving ? <Loader2 className="size-3.5 animate-spin" /> : <Save className="size-3.5" />}
          {saving ? "Saving" : "Save providers"}
        </Btn>
        <span className={`text-xs ${dirty ? "text-agent-status-attention" : "text-muted-foreground"}`}>
          {dirty ? "Unsaved changes" : "In sync with the Gateway"}
        </span>
      </div>

      {actionError ? (
        <p className="rounded-lg border border-destructive/40 bg-destructive/5 px-3 py-2 text-xs text-destructive" role="alert">
          {actionError}
        </p>
      ) : null}
      {notice ? (
        <p className="rounded-lg border border-agent-status-online/30 bg-agent-status-online/5 px-3 py-2 text-xs text-agent-status-online">
          {notice}
        </p>
      ) : null}
    </div>
  );
}
