"use client";

/**
 * The Access tab of the bot detail page (`/bots/:name`).
 *
 * Three questions, three different sources, never merged:
 *
 *   1. **MCP grants** - from `GET /api/bots/{name}/capabilities`: the
 *      declared MCP server list and the server's own enforcement sentence.
 *      The grant editor itself is the `Capabilities` section above this.
 *   2. **Sandbox policy** - no per-bot read is exposed by the Gateway. The
 *      panel says exactly that instead of showing an empty policy that would
 *      read as "no sandbox".
 *   3. **Channels** - bindings are stored per channel, so this reads the
 *      channel roster and then each channel's `bind-bot` answer, keeping only
 *      the bindings that name this bot's record id. The read is capped and the
 *      cap is disclosed; a channel that failed is a failure row with its
 *      reason, never treated as "not bound".
 */

import { useCallback, useEffect, useRef, useState } from "react";

import { ConfirmDialog } from "@/components/primitives/overlays/ConfirmDialog";
import { Btn, inputCls } from "@/components/ui";
import type { CapabilityScope } from "@/lib/bot-capabilities";
import {
  CHANNEL_BINDING_READ_CAP,
  clearBotProviderKey,
  type DetailState,
  fetchBotChannelBindings,
  fetchBotProviderKey,
  setBotProviderKey,
  type TypedFailure,
  typedFailure,
} from "@/lib/bot-detail";
import type { AsyncRead } from "@/lib/use-async-read";
import { settleRead } from "@/lib/use-async-read";

import {
  ListState,
  Notice,
  Row,
  Section,
  sectionReadState,
  VerbatimBadge,
} from "./detail-primitives";
import { AgentHubCard, SECTION_TITLES } from "./hub";

type ScopeState = DetailState<CapabilityScope> | { state: "loading" };

type IdleRead<T> =
  | { state: "idle" }
  | { state: "loading" }
  | { state: "error"; reason: string }
  | { state: "ok"; value: T };

function MissingBotIdNotice({ title, message }: { title: string; message: string }) {
  return (
    <AgentHubCard title={title}>
      <p className="text-sm text-muted-foreground">{message}</p>
    </AgentHubCard>
  );
}

/** Shared idle/loading/error/ok read for a botId-addressed resource. */
function useBotDetailRead<T>(
  botId: string | null,
  fetch: (id: string) => Promise<T>,
): [IdleRead<T>, React.Dispatch<React.SetStateAction<IdleRead<T>>>, (before?: () => void) => void] {
  const [state, setState] = useState<IdleRead<T>>({ state: "idle" });
  const token = useRef(0);
  const fetchRef = useRef(fetch);
  fetchRef.current = fetch;
  const land = useCallback((read: AsyncRead<T>) => {
    if (read.state === "ok") setState({ state: "ok", value: read.value });
    else if (read.state === "error") setState({ state: "error", reason: read.reason });
  }, []);
  const reload = useCallback(
    (before?: () => void) => {
      if (botId === null) return;
      const t = ++token.current;
      setState({ state: "loading" });
      before?.();
      void settleRead(
        () => fetchRef.current(botId),
        () => token.current !== t,
        land,
      );
    },
    [botId, land],
  );
  useEffect(() => {
    if (botId === null) return undefined;
    let live = true;
    const t = ++token.current;
    void settleRead(
      () => fetchRef.current(botId),
      () => !live || token.current !== t,
      land,
    );
    return () => {
      live = false;
    };
  }, [botId, land]);
  return [state, setState, reload];
}

export function BotAccessTab({
  name,
  botId,
  capabilities,
}: {
  name: string;
  /** The bot's record id from the profile read; channel bindings are keyed by it. */
  botId: string | null;
  capabilities: ScopeState;
}) {
  const [channels, , reloadChannels] = useBotDetailRead(botId, fetchBotChannelBindings);
  const retry = () => reloadChannels();

  /* ---- Provider-key reference (its own read, its own token) -------------- */
  const [providerKey, setProviderKey, reloadProviderKey] = useBotDetailRead(
    botId,
    fetchBotProviderKey,
  );
  const [keyProvider, setKeyProvider] = useState("");
  const [keyRef, setKeyRef] = useState("");
  const [keyBusy, setKeyBusy] = useState(false);
  const [keyFailure, setKeyFailure] = useState<TypedFailure | null>(null);
  const [keyNotice, setKeyNotice] = useState<string | null>(null);
  const [confirmClearKey, setConfirmClearKey] = useState(false);
  const retryProviderKey = () => {
    reloadProviderKey(() => setKeyFailure(null));
  };

  const saveProviderKey = async () => {
    if (botId === null || keyBusy) return;
    const provider = keyProvider.trim();
    const ref = keyRef.trim();
    if (provider === "" || ref === "") return;
    setKeyBusy(true);
    setKeyFailure(null);
    setKeyNotice(null);
    try {
      const next = await setBotProviderKey(botId, provider, ref);
      setProviderKey({ state: "ok", value: next });
      setKeyNotice(
        "Saved. The Gateway's stored reference is shown above - the key itself is never sent to this page.",
      );
    } catch (err) {
      setKeyFailure(typedFailure(err));
    } finally {
      setKeyBusy(false);
    }
  };

  // Resolves on success, rejects on a refused clear: the ConfirmDialog owns the
  // pending state and stays open with the server's reason on failure.
  const runClearProviderKey = async () => {
    if (botId === null) return;
    setKeyFailure(null);
    setKeyNotice(null);
    try {
      const next = await clearBotProviderKey(botId);
      setProviderKey({ state: "ok", value: next });
      setKeyNotice(
        next.cleared === true
          ? "Cleared. Only the reference was removed; the key stays in the store."
          : "There was no stored reference to clear.",
      );
      setConfirmClearKey(false);
    } catch (err) {
      setKeyFailure(typedFailure(err));
      throw err;
    }
  };

  return (
    <div className="space-y-6">
      {/* ---- MCP grants ------------------------------------------------- */}
      <Section title={SECTION_TITLES.mcpGrants} state={capabilities}>
        {(scope) => (
          <div className="space-y-2">
            <p className="text-xs text-muted-foreground">
              From <span className="font-mono">GET /api/bots/{name}/capabilities</span> (the
              declared surface; the grant editor is in the Capabilities section).
            </p>
            {scope.declared === null ? (
              <p className="text-sm text-muted-foreground italic">
                The Gateway sent no declared surface, so the MCP server list is unknown rather than
                empty.
              </p>
            ) : scope.declared.mcp_servers === null ? (
              <p className="text-sm text-muted-foreground italic">
                The declared surface carries no MCP server list - not reported, not "none".
              </p>
            ) : scope.declared.mcp_servers.length === 0 ? (
              <p className="text-sm text-muted-foreground">
                The server reported no MCP server on the declared surface.
              </p>
            ) : (
              <ul className="flex flex-wrap gap-1.5">
                {scope.declared.mcp_servers.map((server) => (
                  <li
                    key={server}
                    className="rounded-md border border-border/60 bg-muted/40 px-1.5 py-0.5 font-mono text-xs"
                  >
                    {server}
                  </li>
                ))}
              </ul>
            )}
            <Row label="MCP enforcement" value={scope.enforcement["mcp_servers"]} />
            <Row
              label="Effective grant"
              value={
                scope.effective === null
                  ? null
                  : `${scope.effective.length} capabilit${scope.effective.length === 1 ? "y" : "ies"} admitted`
              }
            />
          </div>
        )}
      </Section>

      {/* ---- Provider key ----------------------------------------------- */}
      {botId === null ? (
        <MissingBotIdNotice
          title={SECTION_TITLES.providerKey}
          message="not reported - the profile read returned no record id, so the provider-key reference cannot be addressed."
        />
      ) : (
        <Section
          title={SECTION_TITLES.providerKey}
          state={sectionReadState(providerKey)}
          action={
            <Btn
              variant="ghost"
              onClick={retryProviderKey}
              disabled={providerKey.state === "loading"}
            >
              Retry
            </Btn>
          }
        >
          {(value) => (
            <div className="space-y-2">
              <p className="text-xs text-muted-foreground">
                From{" "}
                <span className="font-mono">
                  GET/PUT/DELETE /api/admin/bots/{botId}/provider-key
                </span>
                . This is the REFERENCE (provider + key name) the bot points at; the response
                carries no secret value.
              </p>
              <Row label="State" value={value.state} />
              {value.reference === null ? (
                <p className="text-sm italic text-muted-foreground">
                  {value.reason ?? "The server reported no reference and no reason."}
                </p>
              ) : (
                <>
                  <Row label="Provider" value={value.reference.provider} />
                  <Row label="Key reference" value={value.reference.key_ref} />
                </>
              )}
              <Row
                label="Resolvable"
                value={
                  value.resolvable === null
                    ? null
                    : value.resolvable
                      ? "yes - the referenced key resolves in the store"
                      : "no - no stored key matches the reference"
                }
              />
              <Row
                label="Secret store"
                value={
                  value.secret_store_available === null
                    ? null
                    : `${value.secret_store_available ? "available" : "unavailable"}${
                        value.secret_store_repository === null
                          ? ""
                          : ` (${value.secret_store_repository})`
                      }`
                }
              />
              {value.cleared !== null && (
                <Row
                  label="Cleared"
                  value={
                    value.cleared
                      ? "yes - the reference was removed"
                      : "no - there was no stored reference"
                  }
                />
              )}

              <div className="flex flex-wrap items-end gap-1.5 border-t border-border/40 pt-2">
                <label className="flex flex-col gap-0.5">
                  <span className="text-xs text-muted-foreground">provider</span>
                  <input
                    className={`${inputCls} w-40 text-xs`}
                    value={keyProvider}
                    onChange={(event) => setKeyProvider(event.target.value)}
                    aria-label="Provider id for the key reference"
                    disabled={keyBusy}
                  />
                </label>
                <label className="flex min-w-0 flex-1 flex-col gap-0.5">
                  <span className="text-xs text-muted-foreground">key reference</span>
                  <input
                    className={`${inputCls} text-xs`}
                    value={keyRef}
                    onChange={(event) => setKeyRef(event.target.value)}
                    aria-label="Stored key name (a reference, never the secret)"
                    disabled={keyBusy}
                  />
                </label>
                <Btn
                  onClick={() => void saveProviderKey()}
                  disabled={keyBusy || keyProvider.trim() === "" || keyRef.trim() === ""}
                >
                  {keyBusy ? "Saving…" : "Set reference"}
                </Btn>
                <Btn
                  variant="ghost"
                  onClick={() => setConfirmClearKey(true)}
                  disabled={keyBusy || value.configured !== true}
                  title={value.configured === true ? undefined : "No stored reference to clear."}
                >
                  Clear reference
                </Btn>
              </div>

              {keyFailure !== null && (
                <p
                  role="alert"
                  className="rounded-lg border border-destructive/40 bg-destructive/5 px-3 py-2 text-xs text-destructive"
                >
                  The Gateway refused the write
                  {keyFailure.status === null ? "" : ` (HTTP ${keyFailure.status})`}:{" "}
                  <span className="font-mono">{keyFailure.message}</span>
                </p>
              )}
              {keyNotice !== null && <Notice tone="good">{keyNotice}</Notice>}
            </div>
          )}
        </Section>
      )}

      <ConfirmDialog
        open={confirmClearKey}
        title="Clear this bot's provider-key reference?"
        description="Only the reference stored on the bot is removed. The provider key itself stays in the secret store."
        confirmLabel="Clear reference"
        destructive
        onCancel={() => setConfirmClearKey(false)}
        onConfirm={runClearProviderKey}
      />

      {/* ---- Sandbox policy --------------------------------------------- */}
      <AgentHubCard title={SECTION_TITLES.sandboxPolicy}>
        <div className="space-y-2">
          <p className="text-sm text-muted-foreground">
            <span className="italic">not available yet</span> - the Gateway exposes no per-bot
            sandbox-policy read, so this page cannot show one. The policy is held and enforced by
            the sandbox registry at run time; an empty list here would claim &ldquo;no
            sandbox&rdquo;, which is not what an unexposed read means.
          </p>
        </div>
      </AgentHubCard>

      {/* ---- Channels --------------------------------------------------- */}
      {botId === null ? (
        <MissingBotIdNotice
          title={SECTION_TITLES.channels}
          message="not reported - the profile read returned no record id, so a channel binding could not be attributed to this bot."
        />
      ) : (
        <Section
          title={SECTION_TITLES.channels}
          state={sectionReadState(channels)}
          action={
            <Btn variant="ghost" onClick={retry} disabled={channels.state === "loading"}>
              Retry
            </Btn>
          }
        >
          {(value) => (
            <div className="space-y-3">
              <p className="text-xs text-muted-foreground">
                {value.bindings.length} channel{value.bindings.length === 1 ? "" : "s"} bound to
                this bot · {value.channels_checked} of {value.roster_size} roster channel
                {value.roster_size === 1 ? "" : "s"} checked
                {value.capped
                  ? ` (capped at ${CHANNEL_BINDING_READ_CAP}; the rest were not probed)`
                  : ""}
                . Only a binding whose bot id is this bot&apos;s is listed; a channel bound to
                another bot is not shown as this bot&apos;s.
              </p>

              <ListState
                list={value.bindings}
                noListText="The roster answered but no binding list could be built."
                emptyText="No channel reports a binding to this bot."
              >
                {(rows) => (
                  <ul className="space-y-1.5">
                    {rows.map((binding) => (
                      <li
                        key={binding.channel}
                        className="rounded-lg border border-border/60 p-2 text-xs"
                      >
                        <div className="flex flex-wrap items-center gap-1.5">
                          <span className="font-medium">{binding.channel}</span>
                          <VerbatimBadge value={binding.status} empty="status not reported" />
                          {binding.enabled !== null && (
                            <span className="rounded-md border border-border/60 bg-muted/40 px-1.5 py-0.5 text-xs text-muted-foreground">
                              {binding.enabled ? "enabled" : "disabled"}
                            </span>
                          )}
                        </div>
                        <Row label="Default thread" value={binding.default_thread_id} />
                        <Row
                          label="Allowed users"
                          value={
                            binding.allowed_users === null
                              ? null
                              : binding.allowed_users.length === 0
                                ? "cleared (no user allowlist)"
                                : binding.allowed_users.join(", ")
                          }
                        />
                        <Row
                          label="Allowed chats"
                          value={
                            binding.allowed_chats === null
                              ? null
                              : binding.allowed_chats.length === 0
                                ? "cleared (no chat allowlist)"
                                : binding.allowed_chats.join(", ")
                          }
                        />
                        <Row label="Updated" value={binding.updated_at} />
                      </li>
                    ))}
                  </ul>
                )}
              </ListState>

              {value.failures.length > 0 && (
                <Notice tone="warn">
                  {value.failures.length} channel{value.failures.length === 1 ? "" : "s"} could not
                  be read (
                  {value.failures.map((failure) => `${failure.name}: ${failure.reason}`).join("; ")}
                  ). Their binding is unknown, not absent.
                </Notice>
              )}
            </div>
          )}
        </Section>
      )}
    </div>
  );
}
