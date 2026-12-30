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

import { ArrowDown, ArrowUp, KeyRound, Plus, Trash2 } from "lucide-react";
import { type ReactNode, useState } from "react";

import Link from "@/components/Link";
import { Btn, inputCls } from "@/components/ui";
import {
  addProviderId,
  addUniqueString,
  fetchBotProviderSettings,
  moveEntry,
  type ProviderEntry,
  providerAccounts,
  providerSettingsDraft,
  providerSettingsEqual,
  providerSettingsPayload,
  providerSettingsReported,
  removeAt,
  saveBotProviderSettings,
} from "@/lib/bot-access-settings";
import { workspaceViewUrl } from "@/lib/workspace-view";

import {
  renderSettingsLoadState,
  SettingsActionFooter,
  useBotSettingsDraft,
} from "./settings-panel-shared";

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

function ProviderEntrySection({
  title,
  hint,
  notReported,
  emptyText,
  placeholder,
  items,
  saving,
  input,
  onInputChange,
  onChange,
  renderItem,
}: {
  title: string;
  hint: string;
  notReported: string;
  emptyText: string;
  placeholder: string;
  items: ProviderEntry[] | null;
  saving: boolean;
  input: string;
  onInputChange: (next: string) => void;
  onChange: (next: ProviderEntry[]) => void;
  renderItem: (item: ProviderEntry, index: number) => ReactNode;
}) {
  const current = items ?? [];
  return (
    <div className="rounded-lg border border-border/60 p-3">
      <p className="text-xs font-medium">{title}</p>
      <p className="mt-0.5 text-xs text-muted-foreground">{hint}</p>
      {items === null ? (
        <p className="mt-2 text-xs italic text-muted-foreground">{notReported}</p>
      ) : null}
      <div className="mt-2">
        <OrderedRows
          items={current}
          disabled={saving}
          emptyText={emptyText}
          render={renderItem}
          onChange={onChange}
          getKey={(entry) => entry.id || JSON.stringify(entry.raw)}
        />
      </div>
      <div className="mt-2">
        <AddProviderRow
          value={input}
          onChange={onInputChange}
          onAdd={() => {
            onChange(addProviderId(current, input));
            onInputChange("");
          }}
          existing={current}
          placeholder={placeholder}
          disabled={saving}
        />
      </div>
    </div>
  );
}

export function ProvidersKeysPanel({ name }: { name: string }) {
  const [routingInput, setRoutingInput] = useState("");
  const [fallbackInput, setFallbackInput] = useState("");
  const [poolInput, setPoolInput] = useState("");

  const { phase, settings, draft, saving, actionError, notice, dirty, update, reload, commit } =
    useBotSettingsDraft({
      name,
      load: fetchBotProviderSettings,
      toDraft: providerSettingsDraft,
      equal: providerSettingsEqual,
      buildPayload: providerSettingsPayload,
      save: saveBotProviderSettings,
      isUnconfirmed: (next) => !providerSettingsReported(next),
    });

  const loadState = renderSettingsLoadState(
    phase,
    "Loading providers…",
    "Could not load this bot's providers.",
    () => void reload(),
  );
  if (loadState) return loadState;
  if (!settings || !draft) return null;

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
                <span
                  className="text-xs text-muted-foreground"
                  title="The server redacts credentials; this panel never receives them."
                >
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

      <ProviderEntrySection
        title="Routing order"
        hint="Providers are tried in this order. Reorder with the arrows; the Gateway resolves the rest."
        notReported="Routing order not reported by the Gateway."
        emptyText="No routing entries."
        placeholder="provider id"
        items={draft.routing}
        saving={saving}
        input={routingInput}
        onInputChange={setRoutingInput}
        onChange={(next) => update({ routing: next })}
        renderItem={(entry) =>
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
      />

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
                if (
                  fallbackInput.trim() &&
                  !(draft.fallbacks ?? []).includes(fallbackInput.trim())
                ) {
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
            disabled={
              saving ||
              !fallbackInput.trim() ||
              (draft.fallbacks ?? []).includes(fallbackInput.trim())
            }
            onClick={() => {
              update({ fallbacks: addUniqueString(draft.fallbacks ?? [], fallbackInput) });
              setFallbackInput("");
            }}
          >
            <Plus className="size-3" /> Add
          </Btn>
        </div>
      </div>

      <ProviderEntrySection
        title="Credential pools"
        hint="Provider ids whose credentials share a pool. Keys are managed by the operator; only ids are editable here."
        notReported="Credential pools not reported by the Gateway."
        emptyText="No credential pools."
        placeholder="pool provider id"
        items={draft.pools}
        saving={saving}
        input={poolInput}
        onInputChange={setPoolInput}
        onChange={(next) => update({ pools: next })}
        renderItem={(entry) => (
          <span className="block truncate rounded-lg border border-border/60 bg-muted/20 px-2 py-1.5 font-mono text-xs">
            {entry.id || <span className="italic text-muted-foreground">(unnamed entry)</span>}
          </span>
        )}
      />

      <SettingsActionFooter
        dirty={dirty}
        saving={saving}
        saveLabel="Save providers"
        savingLabel="Saving"
        onSave={() => void commit()}
        actionError={actionError}
        notice={notice}
      />
    </div>
  );
}
