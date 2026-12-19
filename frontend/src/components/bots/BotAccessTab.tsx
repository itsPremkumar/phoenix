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

import { Btn } from "@/components/ui";
import type { CapabilityScope } from "@/lib/bot-capabilities";
import {
  CHANNEL_BINDING_READ_CAP,
  fetchBotChannelBindings,
  type BotChannels,
  type DetailState,
} from "@/lib/bot-detail";
import type { AsyncRead } from "@/lib/use-async-read";
import { settleRead } from "@/lib/use-async-read";

import { ListState, Notice, Row, Section, VerbatimBadge } from "./detail-primitives";
import { AgentHubCard, SECTION_TITLES } from "./hub";

type ScopeState = DetailState<CapabilityScope> | { state: "loading" };

type ChannelsState =
  | { state: "idle" }
  | { state: "loading" }
  | { state: "error"; reason: string }
  | { state: "ok"; value: BotChannels };

/** The channels read as a `Section` state; `idle` is rendered outside it. */
function sectionState(channels: ChannelsState): DetailState<BotChannels> | { state: "loading" } {
  switch (channels.state) {
    case "ok":
      return { state: "ok", value: channels.value };
    case "error":
      return { state: "error", reason: channels.reason };
    default:
      return { state: "loading" };
  }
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
  const [channels, setChannels] = useState<ChannelsState>({ state: "idle" });
  // Monotonic token: only the newest read may publish, whether it started from
  // the botId effect or from the Retry button.
  const readToken = useRef(0);

  const land = useCallback((read: AsyncRead<BotChannels>) => {
    if (read.state === "ok") setChannels({ state: "ok", value: read.value });
    else if (read.state === "error") setChannels({ state: "error", reason: read.reason });
  }, []);

  const retry = () => {
    if (botId === null) return;
    const token = ++readToken.current;
    setChannels({ state: "loading" });
    void settleRead(
      () => fetchBotChannelBindings(botId),
      () => readToken.current !== token,
      land,
    );
  };

  useEffect(() => {
    if (botId === null) return undefined;
    let live = true;
    const token = ++readToken.current;
    void settleRead(
      () => fetchBotChannelBindings(botId),
      () => !live || readToken.current !== token,
      land,
    );
    return () => {
      live = false;
    };
  }, [botId, land]);

  return (
    <div className="space-y-6">
      {/* ---- MCP grants ------------------------------------------------- */}
      <Section title={SECTION_TITLES.mcpGrants} state={capabilities}>
        {(scope) => (
          <div className="space-y-2">
            <p className="text-xs text-muted-foreground">
              From <span className="font-mono">GET /api/bots/{name}/capabilities</span> (the declared surface; the
              grant editor is in the Capabilities section).
            </p>
            {scope.declared === null ? (
              <p className="text-sm text-muted-foreground italic">
                The Gateway sent no declared surface, so the MCP server list is unknown rather than empty.
              </p>
            ) : scope.declared.mcp_servers === null ? (
              <p className="text-sm text-muted-foreground italic">
                The declared surface carries no MCP server list - not reported, not "none".
              </p>
            ) : scope.declared.mcp_servers.length === 0 ? (
              <p className="text-sm text-muted-foreground">The server reported no MCP server on the declared surface.</p>
            ) : (
              <ul className="flex flex-wrap gap-1.5">
                {scope.declared.mcp_servers.map((server) => (
                  <li key={server} className="rounded-md border border-border/60 bg-muted/40 px-1.5 py-0.5 font-mono text-xs">
                    {server}
                  </li>
                ))}
              </ul>
            )}
            <Row label="MCP enforcement" value={scope.enforcement["mcp_servers"]} />
            <Row
              label="Effective grant"
              value={scope.effective === null ? null : `${scope.effective.length} capabilit${scope.effective.length === 1 ? "y" : "ies"} admitted`}
            />
          </div>
        )}
      </Section>

      {/* ---- Sandbox policy --------------------------------------------- */}
      <AgentHubCard title={SECTION_TITLES.sandboxPolicy}>
        <div className="space-y-2">
          <Row label="Per-bot sandbox policy" value={null} />
          <p className="text-xs text-muted-foreground">
            The Gateway exposes no per-bot sandbox-policy read, so this page cannot show one. The policy is held and
            enforced by the sandbox registry at run time; an empty list here would claim &ldquo;no sandbox&rdquo;,
            which is not what an unexposed read means.
          </p>
        </div>
      </AgentHubCard>

      {/* ---- Channels --------------------------------------------------- */}
      {botId === null ? (
        <AgentHubCard title={SECTION_TITLES.channels}>
          <p className="text-sm text-muted-foreground">
            not reported - the profile read returned no record id, so a channel binding could not be attributed to
            this bot.
          </p>
        </AgentHubCard>
      ) : (
        <Section
          title={SECTION_TITLES.channels}
          state={sectionState(channels)}
          action={
            <Btn
              variant="ghost"
              onClick={retry}
              disabled={channels.state === "loading"}
            >
              Retry
            </Btn>
          }
        >
          {(value) => (
            <div className="space-y-3">
              <p className="text-xs text-muted-foreground">
                {value.bindings.length} channel{value.bindings.length === 1 ? "" : "s"} bound to this bot ·{" "}
                {value.channels_checked} of {value.roster_size} roster channel
                {value.roster_size === 1 ? "" : "s"} checked
                {value.capped ? ` (capped at ${CHANNEL_BINDING_READ_CAP}; the rest were not probed)` : ""}. Only a
                binding whose bot id is this bot&apos;s is listed; a channel bound to another bot is not shown as
                this bot&apos;s.
              </p>

              <ListState
                list={value.bindings}
                noListText="The roster answered but no binding list could be built."
                emptyText="No channel reports a binding to this bot."
              >
                {(rows) => (
                  <ul className="space-y-1.5">
                    {rows.map((binding) => (
                      <li key={binding.channel} className="rounded-lg border border-border/60 p-2 text-xs">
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
                  {value.failures.length} channel{value.failures.length === 1 ? "" : "s"} could not be read (
                  {value.failures.map((failure) => `${failure.name}: ${failure.reason}`).join("; ")}). Their binding
                  is unknown, not absent.
                </Notice>
              )}
            </div>
          )}
        </Section>
      )}
    </div>
  );
}
