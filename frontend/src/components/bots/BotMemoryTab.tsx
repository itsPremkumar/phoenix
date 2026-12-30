"use client";

/**
 * The Memory tab of the bot detail page (`/bots/:name`).
 *
 * One bot, one memory scope. The scope variant (`bot`, `project:<id>`,
 * `shared:<name>`, `workspace`) is the declaration the profile resolves to,
 * and the storage key is what a bot-mode turn actually reads and writes. This
 * panel never derives either: both arrive from `GET /api/bots/{name}/memory`,
 * and when the route did not send them the rows say "not reported".
 *
 * Five sections, each with its own honest state:
 *   - Memory scope  - variant, key, origin, item count (a real COUNT).
 *   - Latest facts  - live semantic facts with their state; the page is the
 *                     returned page, and a cap is disclosed as a cap.
 *   - Memory items  - every tier's page, with the server's item count beside it.
 *   - Recall search - searches THIS bot's scope through the shared recall
 *                     route, with its own busy / failed / empty states.
 *   - Clear memory  - destructive, so behind `ConfirmDialog` (which owns the
 *                     pending state and shows a refusal inline).
 */

import { useState } from "react";

import { ConfirmDialog } from "@/components/primitives/overlays/ConfirmDialog";
import { Btn, inputCls } from "@/components/ui";
import {
  type BotMemory,
  type BotMemoryCleared,
  type BotRecallResult,
  clearBotMemory,
  type DetailState,
  recallBotMemory,
} from "@/lib/bot-detail";
import { errMsg } from "@/lib/http";

import { CountRow, ListState, Notice, Row, Section, VerbatimBadge } from "./detail-primitives";
import { SECTION_TITLES } from "./hub";

type MemoryState = DetailState<BotMemory> | { state: "loading" };

/** The read limits the recall control offers. */
const RECALL_LIMITS = [5, 10, 25, 50] as const;

export function BotMemoryTab({
  name,
  state,
  onChanged,
}: {
  name: string;
  state: MemoryState;
  /** Re-read the page's bundle after a clear, so counts are the server's new answer. */
  onChanged: () => void | Promise<void>;
}) {
  const [recallQuery, setRecallQuery] = useState("");
  const [recallLimit, setRecallLimit] = useState<number>(10);
  const [recall, setRecall] = useState<BotRecallResult | null>(null);
  const [recallError, setRecallError] = useState<string | null>(null);
  const [recalling, setRecalling] = useState(false);
  const [confirmOpen, setConfirmOpen] = useState(false);
  const [cleared, setCleared] = useState<BotMemoryCleared | null>(null);

  const memory = state.state === "ok" ? state.value : null;
  const scopeKey = memory?.key ?? null;
  // The server refuses to clear the operator's workspace scope on a bot's
  // behalf, so the control is disabled for it rather than offering a request
  // that is guaranteed to fail.
  const clearable = scopeKey !== null && memory?.declared !== "workspace";

  const runRecall = async () => {
    const query = recallQuery.trim();
    if (!query || scopeKey === null || recalling) return;
    setRecalling(true);
    setRecallError(null);
    try {
      setRecall(await recallBotMemory(scopeKey, query, recallLimit));
    } catch (err) {
      setRecall(null);
      setRecallError(errMsg(err));
    } finally {
      setRecalling(false);
    }
  };

  // Resolves on success, rejects on a refused clear: `ConfirmDialog` keeps
  // itself open and prints the server's reason, so a failure is never painted
  // as a success here.
  const runClear = async () => {
    const result = await clearBotMemory(name, name);
    setCleared(result);
    setConfirmOpen(false);
    await onChanged();
  };

  return (
    <div className="space-y-6">
      {/* ---- Scope ------------------------------------------------------ */}
      <Section
        title={SECTION_TITLES.memoryScope}
        state={state}
        action={
          state.state === "error" ? (
            <Btn variant="ghost" onClick={() => void onChanged()}>
              Retry
            </Btn>
          ) : undefined
        }
      >
        {(m) => (
          <div className="space-y-3">
            <div>
              <Row label="Scope variant" value={m.declared} />
              <Row label="Storage key" value={m.key} />
              <Row label="Scope origin" value={m.source} />
              <Row label="Bot record id" value={m.bot_id} />
              <CountRow label="Items in scope" value={m.item_count} />
            </div>
            {m.declared === "workspace" && (
              <Notice tone="warn">
                This bot resolves to the operator&apos;s workspace scope. It can recall from it, but
                nothing may clear it on the bot&apos;s behalf.
              </Notice>
            )}
          </div>
        )}
      </Section>

      {/* ---- Facts ------------------------------------------------------ */}
      <Section title={SECTION_TITLES.memoryFacts} state={state}>
        {(m) => {
          // The count line counts the rows this section renders; the server's
          // own page size is quoted beside it only when the two disagree.
          const shown = m.facts === null ? null : m.facts.length;
          const mismatch =
            shown !== null && m.facts_returned !== null && m.facts_returned !== shown;
          return (
            <div className="space-y-3">
              <p className="text-xs text-muted-foreground">
                {shown === null
                  ? "The Gateway sent no fact list."
                  : `${shown} live fact${shown === 1 ? "" : "s"} shown`}
                {mismatch ? ` · the server said it returned ${m.facts_returned}` : ""}
                {m.facts_limit === null ? "" : ` · read limit ${m.facts_limit}`}
                {m.facts_truncated === true
                  ? " · the page is capped at the limit, so it is not the whole store"
                  : ""}
                {m.facts_count === null
                  ? m.facts_count_basis
                    ? ` · count not measured (${m.facts_count_basis})`
                    : ""
                  : ` · server count ${m.facts_count}`}
              </p>
              <ListState
                list={m.facts}
                noListText="The Gateway sent no fact list, so the latest facts are unknown rather than none."
                emptyText="The server returned no live semantic fact for this scope."
              >
                {(facts) => (
                  <ul className="space-y-1.5">
                    {facts.map((fact, index) => (
                      <li
                        key={fact.id ?? `${String(fact.content ?? "fact")}-${index}`}
                        className="rounded-lg border border-border/60 p-2 text-xs"
                      >
                        <div className="flex flex-wrap items-center gap-1.5">
                          <VerbatimBadge value={fact.state} empty="state not reported" />
                          {fact.tier !== null && (
                            <VerbatimBadge value={fact.tier} empty="tier not reported" />
                          )}
                          {fact.confidence !== null && (
                            <span className="text-muted-foreground">
                              confidence {fact.confidence}
                            </span>
                          )}
                        </div>
                        <p className="mt-1 text-foreground/90">
                          {fact.content ??
                            ([fact.subject, fact.predicate, fact.object]
                              .filter(Boolean)
                              .join(" ") ||
                              "(no content reported)")}
                        </p>
                        <p className="mt-0.5 text-muted-foreground">
                          {fact.updated_at ?? fact.created_at ?? "no timestamp reported"}
                          {fact.superseded_by ? ` · superseded by ${fact.superseded_by}` : ""}
                        </p>
                      </li>
                    ))}
                  </ul>
                )}
              </ListState>
            </div>
          );
        }}
      </Section>

      {/* ---- Items ------------------------------------------------------ */}
      <Section title={SECTION_TITLES.memoryItems} state={state}>
        {(m) => {
          const rows = m.items;
          const shown = rows?.length ?? null;
          // The count is the server's COUNT over the whole scope; when the page
          // is shorter it is because of the read limit, and that is said.
          const capped = shown !== null && m.item_count !== null && m.item_count > shown;
          return (
            <div className="space-y-3">
              <p className="text-xs text-muted-foreground">
                {shown === null
                  ? "The Gateway sent no item list."
                  : `${shown} item${shown === 1 ? "" : "s"} on this page`}
                {m.item_count === null
                  ? " · total count not reported"
                  : ` · ${m.item_count} in scope`}
                {m.items_limit === null ? "" : ` · limit ${m.items_limit}`}
                {capped ? " · the page is capped, not the whole scope" : ""}
              </p>
              <ListState
                list={rows}
                noListText="The Gateway sent no item list, so the scope's contents are unknown rather than empty."
                emptyText="The server reported no memory item in this scope."
              >
                {(items) => (
                  <ul className="space-y-1.5">
                    {items.map((item, index) => (
                      <li
                        key={item.id ?? `${String(item.content ?? "item")}-${index}`}
                        className="rounded-lg border border-border/60 p-2 text-xs"
                      >
                        <div className="flex flex-wrap items-center gap-1.5">
                          <VerbatimBadge value={item.state} empty="state not reported" />
                          <VerbatimBadge
                            value={item.kind ?? item.memory_type}
                            empty="tier not reported"
                          />
                          {item.tags.map((tag) => (
                            <span
                              key={tag}
                              className="rounded-md border border-border/60 bg-muted/40 px-1.5 py-0.5 font-mono text-xs"
                            >
                              {tag}
                            </span>
                          ))}
                        </div>
                        <p className="mt-1 text-foreground/90">
                          {item.content ?? "(no content reported)"}
                        </p>
                        {item.summary && (
                          <p className="mt-0.5 text-muted-foreground">{item.summary}</p>
                        )}
                      </li>
                    ))}
                  </ul>
                )}
              </ListState>
            </div>
          );
        }}
      </Section>

      {/* ---- Recall ----------------------------------------------------- */}
      <Section title={SECTION_TITLES.memoryRecall} state={state}>
        {(m) => (
          <div className="space-y-2">
            <p className="text-xs text-muted-foreground">
              Searches this bot&apos;s own scope
              {m.key ? (
                <>
                  {" "}
                  <span className="font-mono">{m.key}</span>
                </>
              ) : (
                " (the scope key was not reported)"
              )}{" "}
              through <span className="font-mono">POST /memory/cognitive/recall</span>.
            </p>
            <div className="flex flex-wrap items-center gap-2">
              <input
                value={recallQuery}
                onChange={(event) => setRecallQuery(event.target.value)}
                onKeyDown={(event) => {
                  if (event.key === "Enter") void runRecall();
                }}
                placeholder="Search this bot's memory"
                aria-label="Recall query"
                className={`${inputCls} min-w-48 flex-1`}
              />
              <select
                value={recallLimit}
                onChange={(event) => setRecallLimit(Number(event.target.value))}
                aria-label="Recall limit"
                className={inputCls}
              >
                {RECALL_LIMITS.map((limit) => (
                  <option key={limit} value={limit}>
                    {limit} hits
                  </option>
                ))}
              </select>
              <Btn
                onClick={() => void runRecall()}
                disabled={recalling || !recallQuery.trim() || scopeKey === null}
                title={
                  scopeKey === null
                    ? "The bot's memory scope key was not reported, so recall cannot target it"
                    : undefined
                }
              >
                {recalling ? "Searching…" : "Recall"}
              </Btn>
            </div>

            {recallError !== null && (
              <p
                className="rounded-lg border border-destructive/40 bg-destructive/5 px-3 py-2 text-xs text-destructive"
                role="alert"
              >
                The recall failed: <span className="font-mono">{recallError}</span>. No hit list is
                shown for a failed search.
              </p>
            )}

            {recall === null && recallError === null && (
              <p className="text-sm text-muted-foreground">
                No recall run yet. Enter a query and press Recall.
              </p>
            )}

            {recall !== null && (
              <div className="space-y-1.5">
                <p className="text-xs text-muted-foreground">
                  {recall.hits === null
                    ? "The server returned no hit list."
                    : `${recall.hits.length} hit${recall.hits.length === 1 ? "" : "s"}`}
                  {recall.count === null
                    ? " · server count not reported"
                    : ` · server count ${recall.count}`}
                  {recall.tiers === null
                    ? " · tiers not reported"
                    : ` · tiers searched: ${recall.tiers.join(", ") || "none"}`}
                </p>
                <ListState
                  list={recall.hits}
                  noListText="The server returned no hit list, so the result is unknown rather than empty."
                  emptyText={`No hit for "${recall.query}" in this scope.`}
                >
                  {(hits) => (
                    <ul className="space-y-1.5">
                      {hits.map((hit, index) => (
                        <li
                          key={hit.id ?? `hit-${index}`}
                          className="rounded-lg border border-border/60 p-2 text-xs"
                        >
                          <div className="flex flex-wrap items-center gap-1.5">
                            <VerbatimBadge value={hit.tier} empty="tier not reported" />
                            <VerbatimBadge value={hit.state} empty="state not reported" />
                            {hit.confidence !== null && (
                              <span className="text-muted-foreground">
                                confidence {hit.confidence}
                              </span>
                            )}
                          </div>
                          <p className="mt-1 text-foreground/90">
                            {hit.content ?? "(no content reported)"}
                          </p>
                        </li>
                      ))}
                    </ul>
                  )}
                </ListState>
              </div>
            )}
          </div>
        )}
      </Section>

      {/* ---- Clear ------------------------------------------------------ */}
      <Section title={SECTION_TITLES.memoryClear} state={state}>
        {(m) => (
          <div className="space-y-2">
            <p className="text-xs text-muted-foreground">
              Clears every tier stored under{" "}
              <span className="font-mono">{m.key ?? "the bot's scope"}</span>. This is irreversible,
              and the server requires the bot to be named in the request.
            </p>
            <Btn
              variant="danger"
              onClick={() => setConfirmOpen(true)}
              disabled={!clearable}
              title={
                m.key === null
                  ? "The memory scope key was not reported, so there is nothing this page can name to clear"
                  : m.declared === "workspace"
                    ? "The operator's workspace scope cannot be cleared on a bot's behalf"
                    : "Clear this bot's memory scope"
              }
            >
              Clear this bot&apos;s memory…
            </Btn>

            {cleared !== null && (
              <Notice tone="good">
                Cleared {cleared.cleared === null ? "an unreported number of" : cleared.cleared}{" "}
                item
                {cleared.cleared === 1 ? "" : "s"} from{" "}
                <span className="font-mono">{cleared.scope ?? "the scope"}</span>
                {cleared.tiers && cleared.tiers.length > 0
                  ? ` (${cleared.tiers.map((tier) => `${tier.tier}: ${tier.cleared ?? "not reported"}`).join(", ")}).`
                  : "."}
              </Notice>
            )}

            {confirmOpen && (
              <ConfirmDialog
                open
                onCancel={() => setConfirmOpen(false)}
                onConfirm={runClear}
                title="Clear this bot's memory?"
                description={`Every tier under ${m.key ?? "this bot's scope"} is deleted. A recall afterwards will find nothing from before this clear.`}
                confirmLabel="Clear memory"
                destructive
              />
            )}
          </div>
        )}
      </Section>
    </div>
  );
}
