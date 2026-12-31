"use client";

import { AlertTriangle, Loader2, Save } from "lucide-react";
import { useState } from "react";

import { Btn, inputCls } from "@/components/ui";
import {
  CapabilityRefusalError,
  type CapabilityScope,
  capabilityChangeLine,
  capabilityStanding,
  rescopeBotCapabilities,
} from "@/lib/bot-capabilities";
import type { DetailState } from "@/lib/bot-detail";
import { errMsg } from "@/lib/http";
import { Notice, Row, TagList } from "./detail-primitives";

export type ScopeState = DetailState<CapabilityScope> | { state: "loading" };

/** How a save's answer may be read: each arm is a different claim. */
export type SaveReading =
  | { kind: "changed"; line: string }
  | { kind: "stored"; grant: string[] }
  | { kind: "mismatch"; requested: string[]; stored: string[] }
  | { kind: "unconfirmed" };

/**
 * Read a save answer without inventing a confirmation.
 *
 * `changed` is the server's own change record (rendered verbatim). Otherwise
 * the only confirmation the route gives is the stored grant it echoes back
 * (`capabilities` on the PUT summary): a matching grant confirms the save, a
 * different one is a warning, and an absent one confirms nothing.
 */
export function readSaveAnswer(answer: CapabilityScope, requested: string[]): SaveReading {
  const line = capabilityChangeLine(answer);
  if (line) return { kind: "changed", line };
  if (answer.requested === null) return { kind: "unconfirmed" };
  if (sameSet(answer.requested, requested)) return { kind: "stored", grant: answer.requested };
  return { kind: "mismatch", requested, stored: answer.requested };
}

/**
 * The one place a save's answer becomes words.
 *
 * "Saved." appears ONLY for a server field: the change record, or the stored
 * grant the route echoed back. An accepted-but-unconfirmed answer says so
 * instead, and a stored grant that differs from the request is a warning.
 */
export function SaveAnswerNotice({
  answer,
  requested,
}: {
  answer: CapabilityScope;
  requested: string[];
}) {
  const reading = readSaveAnswer(answer, requested);
  if (reading.kind === "changed") {
    return (
      <Notice tone={answer.change?.epoch_moved ? "good" : "neutral"}>
        <span className="font-medium">Saved.</span> {reading.line}
        {answer.change?.note ? ` - ${answer.change.note}` : ""}
      </Notice>
    );
  }
  if (reading.kind === "stored") {
    return (
      <Notice tone="good">
        <span className="font-medium">Saved.</span> The Gateway stored:{" "}
        <span className="font-mono">
          {reading.grant.length ? reading.grant.join(", ") : "none"}
        </span>
        .
      </Notice>
    );
  }
  if (reading.kind === "mismatch") {
    return (
      <Notice tone="warn">
        <span className="font-medium">The Gateway stored a different grant than requested.</span>{" "}
        Requested: <span className="font-mono">{reading.requested.join(", ") || "none"}</span>;
        stored: <span className="font-mono">{reading.stored.join(", ") || "none"}</span>.
      </Notice>
    );
  }
  return (
    <Notice tone="warn">
      <span className="font-medium">The save answer did not report the stored grant.</span> Re-read
      this section to confirm what the Gateway kept.
    </Notice>
  );
}

/**
 * The capability scoping panel on the bot detail page.
 *
 * The Gateway owns the grant. In this build `GET /api/bots/{name}/capabilities`
 * answers the profile's declared surface (`requested_capabilities`, a `declared`
 * block, the catalog) and measures no live ceiling: `effective_capabilities` is
 * null and `effect` is "not_measured". The one write, `PUT`, is a plain
 * bot-profile patch: it stores `capabilities` (and optional toolsets/skills) and
 * answers `{bot_id, capabilities, toolsets, skills}` - no ceiling check, no
 * violation list, no epoch or change record.
 *
 * This panel therefore claims only what that route can produce:
 *
 *  - a ceiling is shown only when the Gateway reports one, and the
 *    "refused with violations" promise is never made without it;
 *  - epoch / version / re-scope rows are omitted when absent instead of
 *    standing as a permanent "not reported";
 *  - "Saved." comes from a server field (the change record or the stored grant
 *    echoed back), never from the mere absence of an error;
 *  - a failed save is not called a refusal: only a structured 422 is one,
 *    because any other failure leaves the write's outcome unknown.
 *
 * The declared surface (toolsets / skills / MCP / memory / model) is shown
 * beside the grant with its own enforcement sentence, because those fields are
 * NOT written by this route and a panel that implied otherwise would be lying
 * at the exact place an operator looks to scope a bot.
 */
export function CapabilityScopePanel({
  name,
  state,
  onSaved,
}: {
  name: string;
  state: ScopeState;
  /** Re-read the page's bundle so every section shows the server's answer. */
  onSaved: () => void | Promise<void>;
}) {
  const [draft, setDraft] = useState<string[] | null>(null);
  const [reason, setReason] = useState("");
  const [saving, setSaving] = useState(false);
  const [failure, setFailure] = useState<{
    kind: "refused" | "unconfirmed";
    message: string;
    violations: string[];
  } | null>(null);
  const [lastSave, setLastSave] = useState<CapabilityScope | null>(null);
  const [lastRequest, setLastRequest] = useState<string[] | null>(null);
  const [reloadError, setReloadError] = useState<string | null>(null);

  if (state.state === "error") {
    return (
      <Notice tone="bad">
        <span className="font-medium">Could not load the capability scope.</span> The gateway said:{" "}
        <span className="font-mono text-xs">{state.reason}</span>
      </Notice>
    );
  }
  if (state.state !== "ok") {
    return <output className="block text-sm text-muted-foreground">Loading…</output>;
  }

  const scope = state.value;
  const baseline = scope.requested ?? scope.effective ?? [];
  const selected = draft ?? baseline;
  const dirty = !sameSet(selected, baseline);
  const authorityFactsReported =
    scope.ceiling !== null || scope.epoch !== null || scope.version !== null;

  const toggle = (capability: string) => {
    // Editing starts a new intent: the previous save's record and a failure
    // that described the PREVIOUS draft no longer describe this one.
    setLastSave(null);
    setLastRequest(null);
    setFailure(null);
    setReloadError(null);
    setDraft(
      selected.includes(capability)
        ? selected.filter((c) => c !== capability)
        : [...selected, capability],
    );
  };

  const save = async () => {
    if (saving || !dirty) return;
    const requested = selected;
    setSaving(true);
    setFailure(null);
    setReloadError(null);
    let saved: CapabilityScope | null = null;
    try {
      saved = await rescopeBotCapabilities(name, requested, reason);
    } catch (err) {
      if (err instanceof CapabilityRefusalError) {
        setFailure({ kind: "refused", message: err.message, violations: err.violations });
      } else {
        // A transport or server failure is not a refusal: the request may
        // have been applied before the error was observed.
        setFailure({ kind: "unconfirmed", message: errMsg(err), violations: [] });
      }
    } finally {
      setSaving(false);
    }
    if (saved === null) return;
    setLastSave(saved);
    setLastRequest(requested);
    setDraft(null);
    setReason("");
    try {
      await onSaved();
    } catch (err) {
      setReloadError(errMsg(err));
    }
  };

  return (
    <div className="space-y-3" data-panel="capability-scope">
      <div>
        <p className="mb-1.5 text-xs text-muted-foreground">Effective grant</p>
        {scope.effective === null ? (
          <p className="text-sm text-muted-foreground italic">
            The Gateway sent no grant — which is not an empty one.
          </p>
        ) : (
          <TagList
            items={scope.effective}
            empty="No capabilities admitted — no capability-gated work can be assigned."
          />
        )}
      </div>

      {(scope.denied?.length ?? 0) > 0 && (
        <Notice tone="warn">
          <span className="font-medium">Denied by the live ceiling:</span>{" "}
          <span className="font-mono">{scope.denied?.join(", ")}</span>. They stay on the profile as
          requested — a raised ceiling admits them again, and dispatch already refuses work that
          needs them.
        </Notice>
      )}

      {(scope.demoted?.length ?? 0) > 0 && (
        <Notice tone="warn">
          <span className="font-medium">Demoted when the ceiling tightened:</span>{" "}
          <span className="font-mono">{scope.demoted?.join(", ")}</span>. The demotion is recorded
          on the profile, not silently dropped.
        </Notice>
      )}

      {authorityFactsReported ? (
        <div>
          {scope.ceiling && (
            <Row
              label="Ceiling"
              value={
                scope.ceiling.max_capability_rank != null
                  ? `rank ≤ ${scope.ceiling.max_capability_rank}`
                  : null
              }
            />
          )}
          {scope.ceiling?.source && <Row label="Ceiling source" value={scope.ceiling.source} />}
          {scope.epoch !== null && <Row label="Epoch" value={scope.epoch} />}
          {scope.version !== null && <Row label="Version" value={String(scope.version)} />}
        </div>
      ) : (
        <p className="text-xs italic text-muted-foreground">
          This Gateway reported no ceiling, epoch or version for the grant, so none is shown here.
          The save below is a plain bot-profile patch.
        </p>
      )}

      {scope.last_rescope && (
        <p className="text-xs text-muted-foreground">
          Last re-scope by <span className="font-mono">{scope.last_rescope.by ?? "unknown"}</span>
          {scope.last_rescope.reason ? ` — ${scope.last_rescope.reason}` : ""}
          {scope.last_rescope.previous
            ? ` (previous: ${scope.last_rescope.previous.join(", ") || "none"})`
            : ""}
        </p>
      )}

      <div className="rounded-lg border border-border/60 bg-muted/20 p-3">
        <p className="text-xs font-medium">Re-scope the grant</p>
        <p className="mt-0.5 text-xs text-muted-foreground">
          {scope.ceiling
            ? "Each pick is marked against the reported ceiling. The Gateway's answer decides the save - a refusal is shown with whatever violations it returns."
            : "The Gateway reported no live ceiling for this grant, so picks cannot be pre-checked here and no refusal is claimed. Saving writes the grant to the bot profile."}
        </p>
        <div className="mt-2 flex flex-wrap gap-1.5">
          {scope.known.length === 0 && (
            <p className="text-xs italic text-muted-foreground">
              The Gateway sent no capability catalog.
            </p>
          )}
          {scope.known.map((entry) => {
            const standing = capabilityStanding(entry, scope.ceiling);
            const checked = selected.includes(entry.name);
            const locked = !checked && standing === "above";
            return (
              <button
                key={entry.name}
                type="button"
                aria-pressed={checked}
                onClick={() => toggle(entry.name)}
                disabled={saving || locked}
                title={
                  standing === "above"
                    ? `rank ${entry.rank} is above the reported ceiling (max ${scope.ceiling?.max_capability_rank ?? "?"}) - the Gateway decides whether to admit it`
                    : standing === "unknown"
                      ? "No ceiling or rank was reported, so this pick cannot be pre-checked."
                      : undefined
                }
                className={`rounded-md border px-1.5 py-0.5 text-xs font-mono transition-colors ${
                  checked
                    ? "border-agent-status-online/40 bg-agent-status-online/10 text-agent-status-online"
                    : locked
                      ? "cursor-not-allowed border-border/40 text-muted-foreground/50"
                      : "border-border/60 text-muted-foreground hover:bg-muted/40"
                }`}
              >
                {entry.name}
                <span className="ml-1 opacity-60">r{entry.rank ?? "?"}</span>
              </button>
            );
          })}
        </div>

        <input
          value={reason}
          onChange={(e) => setReason(e.target.value)}
          placeholder="Reason (recorded on the profile)"
          maxLength={500}
          disabled={saving}
          className={`${inputCls} mt-2.5`}
        />

        <div className="mt-2 flex items-center gap-2">
          <Btn onClick={() => void save()} disabled={!dirty || saving}>
            {saving ? <Loader2 className="size-3.5 animate-spin" /> : <Save className="size-3.5" />}
            {saving ? "Saving" : "Save scope"}
          </Btn>
          {dirty && !saving && (
            <span className="text-xs text-muted-foreground">
              {selected.length} pick{selected.length === 1 ? "" : "s"} will replace the stored
              grant.
            </span>
          )}
        </div>
      </div>

      {failure && (
        <div className="rounded-lg border border-destructive/40 bg-destructive/5 p-3" role="alert">
          <p className="flex items-center gap-1.5 text-xs font-medium text-destructive">
            <AlertTriangle className="size-3.5" />{" "}
            {failure.kind === "refused"
              ? "The grant was refused. Nothing was written."
              : "The save did not complete cleanly. The write may or may not have been applied."}
          </p>
          {failure.message && (
            <p className="mt-1 text-xs text-muted-foreground">{failure.message}</p>
          )}
          {failure.violations.length > 0 ? (
            <ul className="mt-1.5 list-disc space-y-0.5 pl-4 text-xs text-muted-foreground">
              {failure.violations.map((violation) => (
                <li key={violation} className="font-mono">
                  {violation}
                </li>
              ))}
            </ul>
          ) : failure.kind === "refused" ? (
            <p className="mt-1 text-xs text-muted-foreground">
              The Gateway returned no violation list; its message above is the whole answer.
            </p>
          ) : (
            <p className="mt-1 text-xs text-muted-foreground">
              Re-read this section before retrying.
            </p>
          )}
        </div>
      )}

      {lastSave && lastRequest && <SaveAnswerNotice answer={lastSave} requested={lastRequest} />}

      {reloadError && (
        <Notice tone="warn">
          <span className="font-medium">The page could not be re-read after the save.</span>{" "}
          {reloadError}
        </Notice>
      )}

      <div>
        <p className="mb-1 text-xs text-muted-foreground">
          Declared surface{" "}
          <span className="opacity-70">(read-only here — each line says where it bites)</span>
        </p>
        <DeclaredLine
          label="Toolsets"
          value={declaredList(scope.declared?.toolsets)}
          enforcement={scope.enforcement["toolsets"]}
        />
        <DeclaredLine
          label="Skills"
          value={declaredList(scope.declared?.skills)}
          enforcement={scope.enforcement["skills"]}
        />
        <DeclaredLine
          label="MCP servers"
          value={declaredList(scope.declared?.mcp_servers)}
          enforcement={scope.enforcement["mcp_servers"]}
        />
        <DeclaredLine
          label="Memory scope"
          value={scope.declared?.memory_scope ?? null}
          enforcement={scope.enforcement["memory_scope"]}
        />
        <DeclaredLine
          label="Model"
          value={scope.declared?.model ?? null}
          enforcement={scope.enforcement["model"]}
        />
      </div>
    </div>
  );
}

/** A declared list: `null` (server omitted it) is not the same fact as empty. */
function declaredList(items: string[] | null | undefined): string | null {
  if (items === null || items === undefined) return null;
  return items.length ? items.join(", ") : "None declared.";
}

function DeclaredLine({
  label,
  value,
  enforcement,
}: {
  label: string;
  value: string | null;
  enforcement?: string | undefined;
}) {
  return (
    <div className="border-b border-border/40 py-1.5 last:border-0">
      <div className="flex items-start justify-between gap-4">
        <span className="shrink-0 text-xs text-muted-foreground">{label}</span>
        <span
          className={`text-right text-xs break-words font-mono ${value ? "text-foreground" : "text-muted-foreground italic"}`}
        >
          {value || "not reported"}
        </span>
      </div>
      {enforcement && <p className="mt-0.5 text-xs text-muted-foreground/80">{enforcement}</p>}
    </div>
  );
}

/** Content equality of two grants; order is the server's business, not a change. */
function sameSet(a: string[], b: string[]): boolean {
  const left = [...a].sort();
  const right = [...b].sort();
  return left.length === right.length && left.every((value, index) => value === right[index]);
}
