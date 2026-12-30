"use client";
import {
  Check,
  Hammer,
  Play,
  Plus,
  RefreshCw,
  RotateCcw,
  ShieldCheck,
  Trash2,
  X,
} from "lucide-react";
import { useCallback, useState } from "react";
import { useInitialLoad } from "@/components/hooks/use-initial-load";
import {
  PageHeader,
  PageTabs,
  SettingsCard,
  SettingsRow,
  StateBoundary,
} from "@/components/patterns";
import {
  type PendingAction,
  PendingActionDialog,
} from "@/components/primitives/overlays/ConfirmDialog";
import {
  Badge,
  Btn,
  EmptyState,
  ErrorBox,
  Field,
  inputCls,
  Notice,
  SkeletonList,
  SubTabs,
  subTabIds,
} from "@/components/ui";
import type { BenchmarkCaseResult, BenchmarkRunReport, BenchmarkSuite } from "@/lib/benchmarks";
import { listBenchmarkResults, listBenchmarkSuites, runBenchmarkSuite } from "@/lib/benchmarks";
import type {
  EvolutionIdentity,
  EvolutionLedgerEvent,
  EvolutionUpdateState,
} from "@/lib/evolution";
import {
  checkForEvolutionUpdate,
  gateEvolutionCandidate,
  getEvolutionIdentity,
  getEvolutionLedger,
  getEvolutionUpdateState,
  proposeEvolutionCandidate,
  recordEvolutionBenchmark,
  rollbackEvolutionCandidate,
} from "@/lib/evolution";
import { errMsg } from "@/lib/http";
import { parseJsonInput } from "@/lib/json-input";
import type { ApprovalRequest, PolicyDecision, PolicyRule } from "@/lib/policy";
import {
  addPolicy,
  createApproval,
  decideApproval,
  evaluateAction,
  listApprovals,
  listPolicies,
  removePolicy,
} from "@/lib/policy";
import { epochSecondsStamp, rawTimestamp } from "@/lib/time";
import { useNoticeTimer } from "@/lib/use-notice";
import type { SkillEvolutionProposal } from "@/lib/workshop";
import {
  distillSkillDraft,
  evaluateSkillEvolution,
  listWorkshopProposals,
  promoteSkillEvolution,
  proposeSkillEvolution,
  publishSkillDraft,
  rollbackSkillEvolution,
} from "@/lib/workshop";

type Tone = "green" | "amber" | "gray" | "blue" | "red" | "purple" | "cyan" | "indigo";

const STATUS_TONES: Record<string, Tone> = {
  // Skill evolution proposal statuses (backend skills_workshop router/engine)
  proposed: "gray",
  evaluated: "blue",
  moderated: "blue",
  validated: "green",
  promoted: "green",
  rejected: "red",
  rolled_back: "amber",
  // Policy verdicts / approval statuses (alpha/policy/engine.py)
  allow: "green",
  deny: "red",
  approval: "amber",
  pending: "amber",
  approved: "green",
  // Update states (alpha/evolution/release_check.py)
  CHECKING: "blue",
  UPDATE_AVAILABLE: "green",
  UP_TO_DATE: "blue",
  CHECK_FAILED: "red",
  IDLE: "gray",
};

function statusTone(status: string): Tone {
  return STATUS_TONES[status] ?? "gray";
}

function useForgeActionState() {
  const [formError, setFormError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [confirming, setConfirming] = useState<PendingAction | null>(null);
  return { formError, setFormError, busy, setBusy, confirming, setConfirming };
}

/** Compact, verbatim-ish rendering of an API answer for a flash notice. */
function summarize(value: unknown): string {
  let text: string;
  try {
    text = typeof value === "string" ? value : (JSON.stringify(value) ?? String(value));
  } catch {
    text = String(value);
  }
  return text.length > 300 ? `${text.slice(0, 300)}…` : text;
}

async function runForgeForm(options: {
  label: string;
  run: () => Promise<unknown>;
  setError: (message: string | null) => void;
  setBusy: (busy: boolean) => void;
  onNotice: (message: string) => void;
  reload?: (() => Promise<void>) | undefined;
}): Promise<unknown> {
  options.setError(null);
  options.setBusy(true);
  try {
    const result = await options.run();
    options.onNotice(`${options.label}: ${summarize(result)}`);
    await options.reload?.();
    return result;
  } catch (cause) {
    options.setError(`${options.label} failed — ${errMsg(cause)}`);
    return null;
  } finally {
    options.setBusy(false);
  }
}

function strField(record: unknown, key: string): string | null {
  if (record && typeof record === "object") {
    const v = (record as Record<string, unknown>)[key];
    if (typeof v === "string" && v !== "") return v;
  }
  return null;
}

/**
 * Renders the API's own epistemic disclosures — `basis` and `evidence_kind` —
 * whenever the payload carries them. Nothing is invented here: if the record
 * has no such field, no chip is shown (and we never claim one either way).
 */
function BasisChips(props: { record?: unknown }) {
  const basis = strField(props.record, "basis");
  const evidenceKind = strField(props.record, "evidence_kind");
  if (!basis && !evidenceKind) return null;
  const kindTone: Tone =
    evidenceKind === "measured" || evidenceKind === "real"
      ? "green"
      : evidenceKind === "failed"
        ? "red"
        : "amber";
  return (
    <span className="inline-flex items-center gap-1 flex-wrap">
      {basis && <Badge tone="amber">basis: {basis}</Badge>}
      {evidenceKind && <Badge tone={kindTone}>evidence_kind: {evidenceKind}</Badge>}
    </span>
  );
}

/* ──────────────────────────────── The page ──────────────────────────────── */

const FORGE_TABS = [
  { id: "workshop", label: "Skill Workshop" },
  { id: "evolution", label: "Evolution" },
  { id: "policy", label: "Policy" },
  { id: "benchmarks", label: "Benchmarks" },
] as const;

type PanelId = (typeof FORGE_TABS)[number]["id"];

/** The tab's label, shared by the tablist and its panel's accessible name. */
function tabLabel(panel: PanelId): string {
  return FORGE_TABS.find((t) => t.id === panel)?.label ?? panel;
}

/** Narrow a `PageTabs` selection back to this page's own tab union. */
function isPanelId(value: string): value is PanelId {
  return FORGE_TABS.some((t) => t.id === value);
}

type WorkshopView = "proposals" | "authoring";

export function ForgeSection() {
  const [panel, setPanel] = useState<PanelId>("workshop");
  const [notice, setNotice] = useState<string | null>(null);
  const [refreshKey, setRefreshKey] = useState(0);

  const { flash } = useNoticeTimer(setNotice, 8000);

  return (
    <div className="workspace-section flex-1 min-h-0 overflow-y-auto w-full">
      <div className="mx-auto max-w-6xl space-y-4 px-4 py-5 sm:px-6">
        <PageHeader
          title="Forge"
          description="Skill synthesis workshop, bounded evolution, approval policy and the benchmark plane — every value below is read live from the gateway APIs."
          leading={<Hammer className="size-5 text-primary" />}
          actions={
            <Btn variant="ghost" onClick={() => setRefreshKey((k) => k + 1)}>
              <RefreshCw className="size-3.5" /> Refresh
            </Btn>
          }
          tabs={
            <PageTabs
              aria-label="Forge domains"
              items={FORGE_TABS.map((t) => ({ id: t.id, label: t.label }))}
              value={panel}
              onChange={(id) => {
                if (isPanelId(id)) setPanel(id);
              }}
            />
          }
        />
        <p className="text-xs text-muted-foreground">
          Empty and unverified states are shown as such; API-provided `basis` / `evidence_kind`
          disclosures are surfaced when present.
        </p>
        {notice && <Notice message={notice} />}
        <div role="tabpanel" aria-label={tabLabel(panel)} className="space-y-4">
          {panel === "workshop" && <WorkshopPanel refreshKey={refreshKey} onNotice={flash} />}
          {panel === "evolution" && <EvolutionPanel refreshKey={refreshKey} onNotice={flash} />}
          {panel === "policy" && <PolicyPanel refreshKey={refreshKey} onNotice={flash} />}
          {panel === "benchmarks" && <BenchmarksPanel refreshKey={refreshKey} onNotice={flash} />}
        </div>
      </div>
    </div>
  );
}

/* ───────────────────────────── Skill Workshop ───────────────────────────── */

function WorkshopPanel(props: { refreshKey: number; onNotice: (m: string) => void }) {
  const [rows, setRows] = useState<SkillEvolutionProposal[]>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [busyId, setBusyId] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [view, setView] = useState<WorkshopView>("proposals");

  const [dName, setDName] = useState("");
  const [dTitle, setDTitle] = useState("");
  const [dDesc, setDDesc] = useState("");
  const [dSources, setDSources] = useState("");
  const [draft, setDraft] = useState<SkillEvolutionProposal | null>(null);
  const [pMarkdown, setPMarkdown] = useState("");
  const [propSkill, setPropSkill] = useState("");
  const [propTitle, setPropTitle] = useState("");
  const [propCandidate, setPropCandidate] = useState("");
  const [propEvidence, setPropEvidence] = useState("");
  const { formError, setFormError, busy, setBusy, confirming, setConfirming } =
    useForgeActionState();

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      setRows(await listWorkshopProposals());
    } catch (e) {
      // A failed fetch must not render as an empty workshop.
      setRows([]);
      setError(errMsg(e));
    } finally {
      setLoading(false);
    }
  }, []);

  useInitialLoad(load);

  const runAction = async (id: string, label: string, fn: () => Promise<unknown>) => {
    setBusyId(id);
    setActionError(null);
    try {
      const out = await fn();
      props.onNotice(`${label} answered: ${summarize(out)}`);
      await load();
    } catch (e) {
      setActionError(`${label} failed — ${errMsg(e)}`);
    } finally {
      setBusyId(null);
    }
  };

  const onEvaluate = (p: SkillEvolutionProposal) =>
    runAction(p.id, "Evaluate", () => evaluateSkillEvolution(p.id));

  const onPromote = (p: SkillEvolutionProposal) => {
    setConfirming({
      title: `Promote proposal ${p.id}?`,
      description: `The active skill "${p.skill_name}" is only replaced if the gateway accepts the explicit approval (approve:true); auto-promote is off.`,
      confirmLabel: "Promote",
      run: () =>
        runAction(p.id, "Promote", () =>
          promoteSkillEvolution(p.id, { approve: true, reason: "promoted from Forge UI" }),
        ),
    });
  };

  const onRollback = (p: SkillEvolutionProposal) => {
    setConfirming({
      title: `Roll back proposal ${p.id}?`,
      description: "The retained pre-promotion body is restored.",
      confirmLabel: "Roll back",
      destructive: true,
      run: () =>
        runAction(p.id, "Rollback", () =>
          rollbackSkillEvolution(p.id, "rolled back from Forge UI"),
        ),
    });
  };

  const onDistill = async () => {
    setFormError(null);
    setDraft(null);
    setBusy(true);
    try {
      const sources = dSources
        .split("\n")
        .map((s) => s.trim())
        .filter(Boolean);
      if (sources.length === 0) throw new Error("At least one source skill is required.");
      const out = await distillSkillDraft({
        sources,
        ...(dName.trim() ? { name: dName.trim() } : {}),
        ...(dTitle.trim() ? { title: dTitle.trim() } : {}),
      });
      setDraft(out);
      setPMarkdown(typeof out["body"] === "string" ? out["body"] : "");
      props.onNotice(
        `Distilled proposal ${out.id || "(id not returned)"} from ${sources.length} source(s) — review the body below before publishing.`,
      );
    } catch (e) {
      setFormError(errMsg(e));
    } finally {
      setBusy(false);
    }
  };

  const onPublish = async () => {
    setFormError(null);
    setBusy(true);
    try {
      if (!dName.trim()) throw new Error("Skill name is required.");
      if (!dTitle.trim()) throw new Error("Proposal title is required.");
      const out = await publishSkillDraft({
        skill_name: dName.trim(),
        title: dTitle.trim(),
        body: pMarkdown,
        rationale: dDesc,
      });
      props.onNotice(
        `Publish stored proposal ${out.id || "(id not returned)"} with state ${out.status} — the active skill was not modified.`,
      );
      setDraft(null);
    } catch (e) {
      setFormError(errMsg(e));
    } finally {
      setBusy(false);
    }
  };

  const onPropose = async () => {
    setFormError(null);
    setBusy(true);
    try {
      if (!propSkill.trim()) throw new Error("Skill name is required.");
      if (!propTitle.trim()) throw new Error("Proposal title is required.");
      if (!propCandidate.trim()) throw new Error("Candidate markdown is required.");
      const evidence = propEvidence
        .split("\n")
        .map((s) => s.trim())
        .filter(Boolean);
      const created = await proposeSkillEvolution({
        skill_name: propSkill.trim(),
        title: propTitle.trim(),
        body: propCandidate,
        evidence,
      });
      props.onNotice(
        `Proposal ${created.id || "(id not returned)"} created with status ${created.status} — the active skill was not modified.`,
      );
      setPropCandidate("");
      setPropEvidence("");
      await load();
    } catch (e) {
      setFormError(errMsg(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="space-y-4">
      <SubTabs
        id="forge-workshop"
        ariaLabel="Workshop view"
        value={view}
        onChange={(v) => setView(v === "authoring" ? "authoring" : "proposals")}
        tabs={[
          { id: "proposals", label: "Proposals" },
          { id: "authoring", label: "Authoring" },
        ]}
      />

      <div
        role="tabpanel"
        id={subTabIds("forge-workshop", view).panel}
        aria-labelledby={subTabIds("forge-workshop", view).tab}
      >
        {view === "proposals" && (
          <SettingsCard title="Evolution proposals">
            <div className="py-3">
              <StateBoundary
                loading={loading}
                error={
                  error
                    ? `Couldn't load workshop proposals — they are unavailable, not empty. (${error})`
                    : null
                }
                empty={rows.length === 0}
                emptyState={
                  <EmptyState
                    title="No proposals yet"
                    hint="No skill evolution has been proposed through the workshop. Proposals only appear after POST /api/skills/workshop/evolution."
                  />
                }
                skeleton={<SkeletonList rows={4} />}
                onRetry={() => void load()}
              >
                <div className="space-y-2">
                  {actionError && <ErrorBox message={actionError} />}
                  {rows.map((p) => (
                    <div
                      key={p.id}
                      className="rounded-xl border border-border/60 bg-card p-3 space-y-2"
                    >
                      <div className="flex items-center gap-2 flex-wrap">
                        <Badge tone={statusTone(p.status)}>{p.status}</Badge>
                        <span className="text-xs font-semibold">
                          {p.skill_name || "(unnamed skill)"}
                        </span>
                        <span className="text-xs font-mono text-muted-foreground">
                          candidate v{p.candidate_version || "?"}
                          {p.base_version ? ` (base v${p.base_version})` : ""}
                        </span>
                        <BasisChips record={p} />
                      </div>

                      <div className="flex items-center gap-1 flex-wrap">
                        {p.evidence.length === 0 ? (
                          <span className="text-xs text-muted-foreground">
                            No evidence references recorded.
                          </span>
                        ) : (
                          p.evidence.map((e) => (
                            <Badge key={e.ref || JSON.stringify(e)} tone="cyan">
                              {e.ref || "(evidence without ref)"}
                            </Badge>
                          ))
                        )}
                      </div>

                      {p.evaluation ? (
                        <div className="rounded-lg bg-muted/40 p-2.5 space-y-1.5">
                          <div className="flex items-center gap-2 flex-wrap">
                            <span className="text-xs font-semibold">Offline evaluation</span>
                            {typeof p.evaluation.validation_kind === "string" && (
                              <Badge
                                tone={
                                  p.evaluation.validation_kind === "structural-only"
                                    ? "amber"
                                    : "blue"
                                }
                              >
                                {p.evaluation.validation_kind}
                              </Badge>
                            )}
                            {typeof p.evaluation.checks_passed === "number" && (
                              <span className="text-xs text-muted-foreground">
                                {p.evaluation.checks_passed}/{p.evaluation.checks_total} checks
                                passed
                              </span>
                            )}
                            {typeof p.evaluation.score === "number" && (
                              <span className="text-xs text-muted-foreground">
                                score {p.evaluation.score}
                              </span>
                            )}
                          </div>
                          {p.evaluation.validation_kind === "structural-only" && (
                            <p className="text-xs text-agent-status-attention">
                              Structural checks only — runtime behavior was not executed.
                            </p>
                          )}
                          {p.evaluation.error && (
                            <p className="text-xs text-destructive">
                              Evaluation error: {p.evaluation.error}
                            </p>
                          )}
                          {(p.evaluation.findings ?? []).map((f) => (
                            <p key={f} className="text-xs text-muted-foreground">
                              {f}
                            </p>
                          ))}
                        </div>
                      ) : (
                        <p className="text-xs text-muted-foreground">
                          No offline evaluation recorded yet — this candidate is unverified.
                        </p>
                      )}

                      {p.moderation ? (
                        <p className="text-xs text-muted-foreground">
                          moderation: <Badge tone="gray">{p.moderation.status ?? "unknown"}</Badge>{" "}
                          {p.moderation.model
                            ? `model ${p.moderation.model}`
                            : "no model configured"}
                          {p.moderation.reason ? ` — ${p.moderation.reason}` : ""}
                        </p>
                      ) : (
                        <p className="text-xs text-muted-foreground">
                          No moderation result recorded.
                        </p>
                      )}

                      {(p.notes ?? []).length > 0 && (
                        <ul className="space-y-0.5">
                          {(p.notes ?? []).map((n) => (
                            <li key={n} className="text-xs text-muted-foreground">
                              • {n}
                            </li>
                          ))}
                        </ul>
                      )}

                      {p.reject_reason && (
                        <p className="text-xs text-destructive">reject reason: {p.reject_reason}</p>
                      )}

                      <div className="flex items-center gap-1.5 flex-wrap pt-0.5">
                        <Btn
                          variant="ghost"
                          disabled={busyId === p.id}
                          onClick={() => void onEvaluate(p)}
                          ariaLabel="Evaluate: run the offline validation + moderation pass"
                        >
                          Evaluate
                        </Btn>
                        <Btn
                          disabled={busyId === p.id}
                          onClick={() => onPromote(p)}
                          ariaLabel="Promote: requires explicit approval; auto-promote is off"
                        >
                          <Check className="size-3.5" /> Promote
                        </Btn>
                        <Btn
                          variant="danger"
                          disabled={busyId === p.id}
                          onClick={() => onRollback(p)}
                          ariaLabel="Rollback: restore the retained pre-promotion body"
                        >
                          <RotateCcw className="size-3.5" /> Rollback
                        </Btn>
                      </div>
                    </div>
                  ))}
                </div>
              </StateBoundary>
            </div>
          </SettingsCard>
        )}

        {view === "authoring" && (
          <div className="grid grid-cols-1 lg:grid-cols-2 gap-3">
            <SettingsCard title="Distill & publish a draft">
              <div className="py-3 space-y-2">
                <Field label="Skill name">
                  <input
                    className={inputCls}
                    value={dName}
                    onChange={(e) => setDName(e.target.value)}
                    placeholder="research"
                  />
                </Field>
                <Field
                  label="Proposal title"
                  hint="Stored as the proposal's title; required to publish."
                >
                  <input
                    className={inputCls}
                    value={dTitle}
                    onChange={(e) => setDTitle(e.target.value)}
                    placeholder="Sharper research skill"
                  />
                </Field>
                <Field label="Rationale / description" hint="Stored with a published proposal.">
                  <input
                    className={inputCls}
                    value={dDesc}
                    onChange={(e) => setDDesc(e.target.value)}
                    placeholder="Why this skill exists"
                  />
                </Field>
                <Field
                  label="Sources for distill (one per line)"
                  hint="Skill names the distiller merges; at least one is required."
                >
                  <textarea
                    className={`${inputCls} font-mono h-20`}
                    value={dSources}
                    onChange={(e) => setDSources(e.target.value)}
                    placeholder={"research\nwriting"}
                  />
                </Field>
                <div className="flex gap-1.5 flex-wrap">
                  <Btn disabled={busy} onClick={() => void onDistill()}>
                    Distill draft
                  </Btn>
                  <Btn
                    variant="ghost"
                    disabled={busy || !pMarkdown}
                    onClick={() => void onPublish()}
                    ariaLabel="Publish: stores the markdown shown below as a review proposal"
                  >
                    <Plus className="size-3.5" /> Publish
                  </Btn>
                </div>
                {formError && <ErrorBox message={formError} />}

                {draft && (
                  <div className="rounded-lg bg-muted/40 p-2.5 space-y-1.5">
                    <div className="flex items-center gap-2 flex-wrap">
                      <span className="text-xs font-semibold">
                        Draft:{" "}
                        {strField(draft, "title") || draft.skill_name || dName || "(untitled)"}
                      </span>
                      <Badge tone={statusTone(draft.status)}>{draft.status}</Badge>
                      <BasisChips record={draft} />
                    </div>
                    {strField(draft, "rationale") && (
                      <p className="text-xs text-muted-foreground">
                        {strField(draft, "rationale")}
                      </p>
                    )}
                    <Field
                      label="Markdown to publish (sent as body)"
                      hint="Publish stores a review proposal; it does not replace the active skill."
                    >
                      <textarea
                        className={`${inputCls} font-mono h-32`}
                        value={pMarkdown}
                        onChange={(e) => setPMarkdown(e.target.value)}
                      />
                    </Field>
                  </div>
                )}

                <p className="text-xs text-muted-foreground">
                  Distill turns source skills into a stored proposal; Publish stores the authored
                  markdown as a proposal for review. Neither changes the active skill, and both
                  answer with the proposal record.
                </p>
              </div>
            </SettingsCard>

            <SettingsCard title="Propose an evolution (201 — active skill untouched)">
              <div className="py-3 space-y-2">
                <Field label="Existing skill name">
                  <input
                    className={inputCls}
                    value={propSkill}
                    onChange={(e) => setPropSkill(e.target.value)}
                    placeholder="research"
                  />
                </Field>
                <Field label="Proposal title">
                  <input
                    className={inputCls}
                    value={propTitle}
                    onChange={(e) => setPropTitle(e.target.value)}
                    placeholder="Research v2"
                  />
                </Field>
                <Field label="Candidate markdown" hint="The full replacement body for the skill.">
                  <textarea
                    className={`${inputCls} font-mono h-24`}
                    value={propCandidate}
                    onChange={(e) => setPropCandidate(e.target.value)}
                    placeholder={"# research\n..."}
                  />
                </Field>
                <Field
                  label="Evidence references (one per line)"
                  hint="e.g. run:abc123, benchmark:workforce-smoke@v1"
                >
                  <textarea
                    className={`${inputCls} font-mono h-16`}
                    value={propEvidence}
                    onChange={(e) => setPropEvidence(e.target.value)}
                  />
                </Field>
                <Btn disabled={busy} onClick={() => void onPropose()}>
                  Propose
                </Btn>
              </div>
            </SettingsCard>
          </div>
        )}
      </div>

      <PendingActionDialog pending={confirming} onClose={() => setConfirming(null)} />
    </div>
  );
}

/* ─────────────────────────────── Evolution ──────────────────────────────── */

function EvolutionPanel(props: { refreshKey: number; onNotice: (m: string) => void }) {
  const [identity, setIdentity] = useState<EvolutionIdentity | null>(null);
  const [identityError, setIdentityError] = useState<string | null>(null);
  const [updateState, setUpdateState] = useState<EvolutionUpdateState | null>(null);
  const [updateError, setUpdateError] = useState<string | null>(null);
  const [events, setEvents] = useState<EvolutionLedgerEvent[]>([]);
  const [ledgerError, setLedgerError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [checking, setChecking] = useState(false);

  const [surface, setSurface] = useState("");
  const [target, setTarget] = useState("");
  const [payload, setPayload] = useState("{}");
  const [candidateId, setCandidateId] = useState("");
  const [benchmarkJson, setBenchmarkJson] = useState("{}");
  const [baseline, setBaseline] = useState("{}");
  const [humanApproved, setHumanApproved] = useState(false);
  const [autonomous, setAutonomous] = useState(false);
  const [rollbackReason, setRollbackReason] = useState("");
  const [gateOutcome, setGateOutcome] = useState<{ promoted: boolean; reason: string } | null>(
    null,
  );
  const { formError, setFormError, busy, setBusy, confirming, setConfirming } =
    useForgeActionState();

  const load = useCallback(async () => {
    setLoading(true);
    setIdentityError(null);
    setUpdateError(null);
    setLedgerError(null);
    await Promise.all([
      (async () => {
        try {
          setIdentity(await getEvolutionIdentity());
        } catch (e) {
          setIdentity(null);
          setIdentityError(errMsg(e));
        }
      })(),
      (async () => {
        try {
          setUpdateState(await getEvolutionUpdateState());
        } catch (e) {
          setUpdateState(null);
          setUpdateError(errMsg(e));
        }
      })(),
      (async () => {
        try {
          setEvents(await getEvolutionLedger());
        } catch (e) {
          setEvents([]);
          setLedgerError(errMsg(e));
        }
      })(),
    ]);
    setLoading(false);
  }, []);

  useInitialLoad(load);

  const onCheck = async () => {
    setChecking(true);
    setFormError(null);
    try {
      const state = await checkForEvolutionUpdate();
      setUpdateState(state);
      props.onNotice(
        `Update check answered: state ${state.state}${state.error ? ` — ${state.error}` : ""}`,
      );
    } catch (e) {
      setFormError(`Update check failed — ${errMsg(e)}`);
    } finally {
      setChecking(false);
    }
  };

  const withForm = (label: string, fn: () => Promise<unknown>) =>
    runForgeForm({ label, run: fn, setError: setFormError, setBusy, onNotice: props.onNotice });

  const onPropose = () =>
    withForm("Propose candidate", async () => {
      if (!surface.trim() || !target.trim()) throw new Error("Surface and target are required.");
      const parsed = parseJsonInput(payload, "Payload") as Record<string, unknown>;
      const out = await proposeEvolutionCandidate({
        surface: surface.trim(),
        target: target.trim(),
        payload: parsed,
      });
      const cid = strField(out, "candidate_id");
      if (cid) setCandidateId(cid);
      return out;
    });

  const onRecordBenchmark = () =>
    withForm("Record benchmark", async () => {
      if (!candidateId.trim()) throw new Error("Candidate ID is required.");
      const parsed = parseJsonInput(benchmarkJson, "Benchmark") as Record<string, unknown>;
      return recordEvolutionBenchmark(candidateId.trim(), parsed);
    });

  const onGate = async () => {
    setGateOutcome(null);
    const out = await withForm("Gate", async () => {
      if (!candidateId.trim()) throw new Error("Candidate ID is required.");
      const parsed = parseJsonInput(baseline, "Baseline") as Record<string, unknown>;
      return gateEvolutionCandidate(candidateId.trim(), {
        baseline: parsed,
        human_approved: humanApproved,
        autonomous_mode: autonomous,
      });
    });
    if (out && typeof out === "object" && "promoted" in out) {
      setGateOutcome(out as { promoted: boolean; reason: string });
    }
  };

  const onRollbackCandidate = () => {
    setConfirming({
      title: `Roll back candidate ${candidateId.trim()}?`,
      confirmLabel: "Roll back",
      run: async () => {
        await withForm("Rollback", async () => {
          if (!candidateId.trim()) throw new Error("Candidate ID is required.");
          return rollbackEvolutionCandidate(candidateId.trim(), rollbackReason);
        });
      },
    });
  };

  return (
    <div className="space-y-4">
      <div className="grid grid-cols-1 lg:grid-cols-2 gap-3">
        <SettingsCard title="Runtime identity">
          <div className="py-3 space-y-3">
            <StateBoundary
              loading={loading && !identity && !identityError}
              error={
                identityError
                  ? `Identity is unavailable, not unknown-by-default. (${identityError})`
                  : null
              }
              empty={identity === null}
              emptyState={
                <EmptyState
                  title="No identity record"
                  hint="The gateway returned no identity payload."
                />
              }
              skeleton={<SkeletonList rows={3} />}
              onRetry={() => void load()}
            >
              {identity && (
                <div className="space-y-1.5 text-xs">
                  <div className="flex items-center gap-2 flex-wrap">
                    <span className="font-mono">{identity.agentId}</span>
                    <Badge tone="blue">v{identity.alphaVersion}</Badge>
                    <BasisChips record={identity} />
                  </div>
                  <p>
                    commit: <span className="font-mono">{identity.gitCommit}</span>{" "}
                    <span className="text-muted-foreground">
                      (source: {identity.gitCommitSource})
                    </span>
                  </p>
                  {identity.gitCommitNote && (
                    <p className="text-muted-foreground">{identity.gitCommitNote}</p>
                  )}
                  <p className="text-muted-foreground">
                    {identity.os} • {identity.architecture} • {identity.runtime} • channel{" "}
                    {identity.releaseChannel}
                  </p>
                  <div className="flex gap-1 flex-wrap">
                    {identity.capabilities.map((c) => (
                      <Badge key={c} tone="cyan">
                        {c}
                      </Badge>
                    ))}
                  </div>
                </div>
              )}
            </StateBoundary>

            <div className="pt-2 border-t border-border/50 space-y-1.5">
              <p className="text-xs font-semibold">Update state</p>
              <StateBoundary
                loading={updateError === null && updateState === null}
                error={
                  updateError ? `Update state is unavailable, not idle. (${updateError})` : null
                }
                skeleton={<SkeletonList rows={1} />}
                onRetry={() => void load()}
              >
                {updateState && (
                  <div className="space-y-1 text-xs">
                    <div className="flex items-center gap-2 flex-wrap">
                      <Badge tone={statusTone(updateState.state)}>{updateState.state}</Badge>
                      <span className="text-muted-foreground">
                        checked {fmtEpochSafe(updateState.checkedAt)}
                      </span>
                    </div>
                    <p className="text-muted-foreground">
                      installed {updateState.installedVersion ?? "—"} • latest{" "}
                      {updateState.latestTag ?? "no tag recorded"}
                    </p>
                    {updateState.error && <p className="text-destructive">{updateState.error}</p>}
                    <Btn
                      variant="ghost"
                      disabled={checking}
                      onClick={() => void onCheck()}
                      ariaLabel="Check for updates: runs a GitHub latest-release check from the gateway"
                    >
                      {checking ? "Checking…" : "Check for updates"}
                    </Btn>
                  </div>
                )}
              </StateBoundary>
            </div>
            {formError && <ErrorBox message={formError} />}
          </div>
        </SettingsCard>

        <SettingsCard title="Evolution ledger">
          <div className="py-3">
            <StateBoundary
              loading={loading && !events.length && !ledgerError}
              error={ledgerError ? `Ledger is unavailable, not empty. (${ledgerError})` : null}
              empty={events.length === 0}
              emptyState={
                <EmptyState
                  title="No ledger events"
                  hint="Nothing has been proposed, gated or rolled back in this gateway process — the ledger is genuinely empty, not filtered."
                />
              }
              skeleton={<SkeletonList rows={3} />}
              onRetry={() => void load()}
            >
              <div className="space-y-1 max-h-72 overflow-y-auto pr-1">
                {events.map((ev) => (
                  <div
                    key={`${ev.event}-${ev.candidate_id ?? ""}-${ev.at ?? ""}`}
                    className="rounded-lg bg-muted/40 px-2 py-1.5 text-xs flex items-start gap-2 flex-wrap"
                  >
                    <Badge tone={statusTone(ev.event)}>{ev.event}</Badge>
                    {ev.candidate_id && (
                      <span className="font-mono text-muted-foreground">{ev.candidate_id}</span>
                    )}
                    <span className="text-muted-foreground ml-auto">
                      {epochSecondsStamp(ev.at)}
                    </span>
                    {strField(ev, "reason") && (
                      <span className="w-full text-muted-foreground">{strField(ev, "reason")}</span>
                    )}
                    <BasisChips record={ev} />
                  </div>
                ))}
              </div>
            </StateBoundary>
          </div>
        </SettingsCard>
      </div>

      <SettingsCard title="Candidate tools (propose → benchmark → gate → rollback)">
        <div className="py-3 space-y-2">
          <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
            <div className="space-y-2">
              <Field label="Surface">
                <input
                  className={inputCls}
                  value={surface}
                  onChange={(e) => setSurface(e.target.value)}
                  placeholder="prompt"
                />
              </Field>
              <Field label="Target">
                <input
                  className={inputCls}
                  value={target}
                  onChange={(e) => setTarget(e.target.value)}
                  placeholder="summarizer"
                />
              </Field>
              <Field label="Payload (JSON object)">
                <textarea
                  className={`${inputCls} font-mono h-16`}
                  value={payload}
                  onChange={(e) => setPayload(e.target.value)}
                />
              </Field>
              <Btn disabled={busy} onClick={() => void onPropose()}>
                Propose candidate
              </Btn>
            </div>
            <div className="space-y-2">
              <Field
                label="Candidate ID"
                hint="Prefilled from the propose answer when the API returns one."
              >
                <input
                  className={inputCls}
                  value={candidateId}
                  onChange={(e) => setCandidateId(e.target.value)}
                />
              </Field>
              <Field label="Benchmark report (JSON)">
                <textarea
                  className={`${inputCls} font-mono h-16`}
                  value={benchmarkJson}
                  onChange={(e) => setBenchmarkJson(e.target.value)}
                />
              </Field>
              <Btn variant="ghost" disabled={busy} onClick={() => void onRecordBenchmark()}>
                Record benchmark
              </Btn>
              <Field label="Gate baseline (JSON)">
                <textarea
                  className={`${inputCls} font-mono h-16`}
                  value={baseline}
                  onChange={(e) => setBaseline(e.target.value)}
                />
              </Field>
              <SettingsRow label="human_approved">
                <input
                  type="checkbox"
                  aria-label="human_approved"
                  checked={humanApproved}
                  onChange={(e) => setHumanApproved(e.target.checked)}
                />
              </SettingsRow>
              <SettingsRow
                label="autonomous_mode"
                description="off unless a human explicitly grants it"
              >
                <input
                  type="checkbox"
                  aria-label="autonomous_mode (off unless a human explicitly grants it)"
                  checked={autonomous}
                  onChange={(e) => setAutonomous(e.target.checked)}
                />
              </SettingsRow>
              <Btn
                disabled={busy}
                onClick={() => void onGate()}
                ariaLabel="Gate: omission never grants autonomy - both flags default to false"
              >
                <ShieldCheck className="size-3.5" /> Gate
              </Btn>
              {gateOutcome && (
                <div className="rounded-lg bg-muted/40 p-2 space-y-1 text-xs">
                  <Badge tone={gateOutcome.promoted ? "green" : "amber"}>
                    {gateOutcome.promoted ? "promoted" : "not promoted"}
                  </Badge>
                  <p className="text-muted-foreground">
                    {gateOutcome.reason || "(no reason returned)"}
                  </p>
                </div>
              )}
              <Field label="Rollback reason">
                <input
                  className={inputCls}
                  value={rollbackReason}
                  onChange={(e) => setRollbackReason(e.target.value)}
                />
              </Field>
              <Btn
                variant="danger"
                disabled={busy || !candidateId.trim()}
                onClick={onRollbackCandidate}
              >
                <RotateCcw className="size-3.5" /> Rollback candidate
              </Btn>
            </div>
          </div>
          {formError && <ErrorBox message={formError} />}
        </div>
      </SettingsCard>

      <PendingActionDialog
        pending={confirming}
        onClose={() => setConfirming(null)}
        forceDestructive
      />
    </div>
  );
}

/** ISO timestamp → locale string, honestly falling back to the raw text. */
function fmtEpochSafe(iso: string | null): string {
  if (!iso) return "never";
  // `raw`: an unreadable server stamp is shown verbatim, never as "now".
  return rawTimestamp(iso, "never");
}

/**
 * For a `created_at`. Deliberately NOT `fmtEpochSafe`: that renders an absent
 * value as "never", which is right for a last-checked time and wrong here — a
 * policy that exists was certainly created, so an absent timestamp means the
 * Gateway did not report *when*, not that it never happened.
 */
function fmtCreatedAt(iso: string | null | undefined): string {
  if (!iso) return "time not reported";
  return rawTimestamp(iso, "time not reported");
}

/* ───────────────────────────────── Policy ───────────────────────────────── */

function PolicyPanel(props: { refreshKey: number; onNotice: (m: string) => void }) {
  const [policies, setPolicies] = useState<PolicyRule[]>([]);
  const [approvals, setApprovals] = useState<ApprovalRequest[]>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const [action, setAction] = useState("");
  const [actor, setActor] = useState("*");
  const [projectId, setProjectId] = useState("*");
  const [decision, setDecision] = useState<PolicyDecision | null>(null);
  const [evalBusy, setEvalBusy] = useState(false);
  const [evalError, setEvalError] = useState<string | null>(null);

  const [pattern, setPattern] = useState("");
  const [auto, setAuto] = useState<"allow" | "deny" | "approval">("allow");
  const [note, setNote] = useState("");
  const [newAction, setNewAction] = useState("");
  const [newReason, setNewReason] = useState("");
  const { formError, setFormError, busy, setBusy, confirming, setConfirming } =
    useForgeActionState();

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const [p, a] = await Promise.all([listPolicies(), listApprovals()]);
      setPolicies(p);
      setApprovals(a);
    } catch (e) {
      setPolicies([]);
      setApprovals([]);
      setError(errMsg(e));
    } finally {
      setLoading(false);
    }
  }, []);

  useInitialLoad(load);

  const onEvaluate = async () => {
    setEvalBusy(true);
    setEvalError(null);
    setDecision(null);
    try {
      if (!action.trim()) throw new Error("Action is required.");
      setDecision(
        await evaluateAction(action.trim(), actor.trim() || "*", projectId.trim() || "*"),
      );
    } catch (e) {
      setEvalError(errMsg(e));
    } finally {
      setEvalBusy(false);
    }
  };

  const withForm = (label: string, fn: () => Promise<unknown>) =>
    runForgeForm({
      label,
      run: fn,
      setError: setFormError,
      setBusy,
      onNotice: props.onNotice,
      reload: load,
    });

  const onAdd = () =>
    withForm("Add policy", async () => {
      if (!pattern.trim()) throw new Error("Action pattern is required.");
      return addPolicy({
        action_pattern: pattern.trim(),
        actor: actor.trim() || "*",
        project_id: projectId.trim() || "*",
        auto,
        note,
      });
    });

  const onRemove = (p: PolicyRule) => {
    setConfirming({
      title: `Remove policy ${p.policy_id}?`,
      description: p.action_pattern,
      confirmLabel: "Remove",
      run: async () => {
        await withForm("Remove policy", () => removePolicy(p.policy_id));
      },
    });
  };

  const onCreateApproval = () =>
    withForm("Create approval", async () => {
      if (!newAction.trim()) throw new Error("Action is required.");
      return createApproval({ action: newAction.trim(), reason: newReason });
    });

  const onDecide = (r: ApprovalRequest, approved: boolean) =>
    withForm(approved ? "Approve" : "Reject", () => decideApproval(r.request_id, approved));

  return (
    <div className="space-y-4">
      <div className="grid grid-cols-1 lg:grid-cols-2 gap-3">
        <SettingsCard title="Evaluate an action">
          <div className="py-3 space-y-2">
            <Field label="Action" hint="e.g. shell.exec, files.delete, chat.send">
              <input
                className={inputCls}
                value={action}
                onChange={(e) => setAction(e.target.value)}
              />
            </Field>
            <div className="grid grid-cols-2 gap-2">
              <Field label="Actor">
                <input
                  className={inputCls}
                  value={actor}
                  onChange={(e) => setActor(e.target.value)}
                />
              </Field>
              <Field label="Project">
                <input
                  className={inputCls}
                  value={projectId}
                  onChange={(e) => setProjectId(e.target.value)}
                />
              </Field>
            </div>
            <Btn disabled={evalBusy} onClick={() => void onEvaluate()}>
              {evalBusy ? "Evaluating…" : "Evaluate"}
            </Btn>
            {evalError && <ErrorBox message={`Evaluation failed — ${evalError}`} />}
            {decision && (
              <div className="rounded-lg bg-muted/40 p-2.5 space-y-1.5">
                <div className="flex items-center gap-2 flex-wrap">
                  <Badge tone={statusTone(decision.verdict)}>{decision.verdict}</Badge>
                  <BasisChips record={decision} />
                </div>
                <p className="text-xs text-muted-foreground">{decision.reason}</p>
                <p className="text-xs">
                  matched rule:{" "}
                  {decision.matched_rule ? (
                    <span className="font-mono">{decision.matched_rule}</span>
                  ) : (
                    <span className="text-muted-foreground">
                      none — the engine failed closed to approval
                    </span>
                  )}
                </p>
              </div>
            )}
          </div>
        </SettingsCard>

        <SettingsCard title="Operator policies">
          <p className="py-3 text-xs text-muted-foreground">
            These are the operator-added rows only — base rules live server-side and are not
            editable from here.
          </p>
          <div className="py-3">
            <StateBoundary
              loading={loading}
              error={error ? `Policies are unavailable, not empty. (${error})` : null}
              empty={policies.length === 0}
              emptyState={
                <EmptyState
                  title="No operator policies"
                  hint="Only base rules are in effect; nothing has been added through POST /api/policy/policies."
                />
              }
              skeleton={<SkeletonList rows={3} />}
              onRetry={() => void load()}
            >
              <div className="space-y-1.5">
                {policies.map((p) => (
                  <div
                    key={p.policy_id}
                    className="rounded-lg bg-muted/40 px-2.5 py-2 text-xs space-y-1"
                  >
                    <div className="flex items-center gap-2 flex-wrap">
                      <Badge tone={statusTone(p.auto)}>{p.auto}</Badge>
                      <span className="font-mono">{p.action_pattern}</span>
                      <span className="text-muted-foreground">
                        actor {p.actor} • project {p.project_id}
                      </span>
                      <BasisChips record={p} />
                      <Btn
                        variant="danger"
                        className="ml-auto"
                        onClick={() => onRemove(p)}
                        ariaLabel="Delete this policy"
                      >
                        <Trash2 className="size-3.5" />
                      </Btn>
                    </div>
                    {p.note && <p className="text-muted-foreground">{p.note}</p>}
                    <p className="text-xs text-muted-foreground">
                      added {fmtCreatedAt(p.created_at)}
                    </p>
                  </div>
                ))}
              </div>
            </StateBoundary>
          </div>
          <div className="py-3 space-y-2">
            <Field label="Action pattern">
              <input
                className={inputCls}
                value={pattern}
                onChange={(e) => setPattern(e.target.value)}
                placeholder="shell.*"
              />
            </Field>
            <Field label="Verdict (auto)">
              <select
                className={inputCls}
                value={auto}
                onChange={(e) => setAuto(e.target.value as "allow" | "deny" | "approval")}
              >
                <option value="allow">allow</option>
                <option value="deny">deny</option>
                <option value="approval">approval</option>
              </select>
            </Field>
            <Field label="Note">
              <input className={inputCls} value={note} onChange={(e) => setNote(e.target.value)} />
            </Field>
            <Btn disabled={busy} onClick={() => void onAdd()}>
              <Plus className="size-3.5" /> Add policy
            </Btn>
          </div>
        </SettingsCard>
      </div>

      <SettingsCard title="Human approvals">
        <div className="py-3">
          <StateBoundary
            loading={loading}
            error={error ? `Approvals are unavailable, not empty. (${error})` : null}
            empty={approvals.length === 0}
            emptyState={
              <EmptyState
                title="No approval requests"
                hint="Nothing is waiting on a human decision right now."
              />
            }
            skeleton={<SkeletonList rows={2} />}
            onRetry={() => void load()}
          >
            <div className="space-y-1.5">
              {approvals.map((r) => (
                <div
                  key={r.request_id}
                  className="rounded-lg bg-muted/40 px-2.5 py-2 text-xs flex items-center gap-2 flex-wrap"
                >
                  <Badge tone={statusTone(r.status)}>{r.status}</Badge>
                  <span className="font-mono">{r.action}</span>
                  <span className="text-muted-foreground">
                    {r.actor} • {r.project_id}
                  </span>
                  <BasisChips record={r} />
                  {r.reason && <span className="w-full text-muted-foreground">{r.reason}</span>}
                  <span className="text-xs text-muted-foreground">
                    {fmtCreatedAt(r.created_at)}
                  </span>
                  {r.decided_by && (
                    <span className="text-xs text-muted-foreground">decided by {r.decided_by}</span>
                  )}
                  {r.status === "pending" && (
                    <span className="ml-auto flex gap-1.5">
                      <Btn disabled={busy} onClick={() => void onDecide(r, true)}>
                        <Check className="size-3.5" /> Approve
                      </Btn>
                      <Btn variant="danger" disabled={busy} onClick={() => void onDecide(r, false)}>
                        <X className="size-3.5" /> Reject
                      </Btn>
                    </span>
                  )}
                </div>
              ))}
            </div>
          </StateBoundary>
        </div>
        <div className="py-3 grid grid-cols-1 md:grid-cols-3 gap-2 items-end">
          <Field label="Action to request">
            <input
              className={inputCls}
              value={newAction}
              onChange={(e) => setNewAction(e.target.value)}
            />
          </Field>
          <Field label="Reason">
            <input
              className={inputCls}
              value={newReason}
              onChange={(e) => setNewReason(e.target.value)}
            />
          </Field>
          <Btn disabled={busy} onClick={() => void onCreateApproval()}>
            <Plus className="size-3.5" /> Request approval
          </Btn>
        </div>
        {formError && (
          <div className="py-3">
            <ErrorBox message={formError} />
          </div>
        )}
      </SettingsCard>

      <PendingActionDialog
        pending={confirming}
        onClose={() => setConfirming(null)}
        forceDestructive
      />
    </div>
  );
}

/* ─────────────────────────────── Benchmarks ─────────────────────────────── */

function BenchmarksPanel(props: { refreshKey: number; onNotice: (m: string) => void }) {
  const [suites, setSuites] = useState<BenchmarkSuite[]>([]);
  const [results, setResults] = useState<BenchmarkCaseResult[]>([]);
  const [suitesError, setSuitesError] = useState<string | null>(null);
  const [resultsError, setResultsError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [running, setRunning] = useState<string | null>(null);
  const [runError, setRunError] = useState<string | null>(null);
  const [report, setReport] = useState<BenchmarkRunReport | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    setSuitesError(null);
    setResultsError(null);
    await Promise.all([
      (async () => {
        try {
          setSuites(await listBenchmarkSuites());
        } catch (e) {
          setSuites([]);
          setSuitesError(errMsg(e));
        }
      })(),
      (async () => {
        try {
          setResults(await listBenchmarkResults());
        } catch (e) {
          setResults([]);
          setResultsError(errMsg(e));
        }
      })(),
    ]);
    setLoading(false);
  }, []);

  useInitialLoad(load);

  const onRun = async (name: string) => {
    setRunning(name);
    setRunError(null);
    setReport(null);
    try {
      const r = await runBenchmarkSuite(name);
      setReport(r);
      props.onNotice(
        `Suite "${name}" finished: ${r.passed}/${r.total} passed, ${r.failed} failed.`,
      );
      // Refresh the recorded-results list so the new rows appear below.
      try {
        setResults(await listBenchmarkResults());
      } catch (e) {
        setResultsError(errMsg(e));
      }
    } catch (e) {
      setRunError(`${name} could not be run — ${errMsg(e)}`);
    } finally {
      setRunning(null);
    }
  };

  return (
    <div className="space-y-4">
      <div className="grid grid-cols-1 lg:grid-cols-2 gap-3">
        <SettingsCard title="Registered suites">
          <div className="py-3 space-y-2">
            <StateBoundary
              loading={loading && suites.length === 0 && !suitesError}
              error={suitesError ? `Suites are unavailable, not empty. (${suitesError})` : null}
              empty={suites.length === 0}
              emptyState={
                <EmptyState
                  title="No suites registered"
                  hint="The gateway reports zero registered benchmark suites — nothing to run."
                />
              }
              skeleton={<SkeletonList rows={3} />}
              onRetry={() => void load()}
            >
              <div className="space-y-1.5">
                {suites.map((s) => (
                  <div
                    key={`${s.name}@${s.version}`}
                    className="rounded-lg bg-muted/40 px-2.5 py-2 text-xs flex items-center gap-2 flex-wrap"
                  >
                    <span className="font-mono font-semibold">{s.name}</span>
                    <Badge tone="blue">{s.version}</Badge>
                    <span className="text-muted-foreground">{s.cases} cases</span>
                    <BasisChips record={s} />
                    <Btn
                      variant="ghost"
                      className="ml-auto"
                      disabled={running !== null}
                      onClick={() => void onRun(s.name)}
                      ariaLabel="Run every case in this suite now"
                    >
                      <Play className="size-3.5" /> {running === s.name ? "Running…" : "Run"}
                    </Btn>
                  </div>
                ))}
              </div>
            </StateBoundary>
            {runError && <ErrorBox message={runError} />}

            {report && (
              <div className="rounded-lg border border-border/60 p-2.5 space-y-1.5">
                <div className="flex items-center gap-2 flex-wrap">
                  <span className="text-xs font-semibold font-mono">
                    {report.suite}@{report.version}
                  </span>
                  <Badge tone={report.failed === 0 ? "green" : "red"}>
                    {report.passed}/{report.total} passed
                  </Badge>
                  <span className="text-xs text-muted-foreground">failed {report.failed}</span>
                  <BasisChips record={report} />
                </div>
                {report.results.length === 0 ? (
                  <p className="text-xs text-muted-foreground">
                    The run returned no per-case rows.
                  </p>
                ) : (
                  <div className="space-y-1">
                    {report.results.map((r) => (
                      <div
                        key={r.result_id || r.case_id}
                        className="text-xs flex items-center gap-2 flex-wrap"
                      >
                        <Badge tone={r.passed ? "green" : "red"}>
                          {r.passed ? "pass" : "fail"}
                        </Badge>
                        <span className="font-mono">{r.case_id}</span>
                        <span className="text-muted-foreground">score {r.score}</span>
                        <BasisChips record={r} />
                        {r.detail && (
                          <span className="w-full text-muted-foreground">{r.detail}</span>
                        )}
                      </div>
                    ))}
                  </div>
                )}
              </div>
            )}
          </div>
        </SettingsCard>

        <SettingsCard title="Recorded results">
          <div className="py-3">
            <StateBoundary
              loading={loading && results.length === 0 && !resultsError}
              error={resultsError ? `Results are unavailable, not empty. (${resultsError})` : null}
              empty={results.length === 0}
              emptyState={
                <EmptyState
                  title="No recorded results"
                  hint="No benchmark case has been recorded by this gateway process — run a suite to produce real results. Nothing is faked or back-filled."
                />
              }
              skeleton={<SkeletonList rows={3} />}
              onRetry={() => void load()}
            >
              <div className="space-y-1.5 max-h-96 overflow-y-auto pr-1">
                {results.map((r) => (
                  <div
                    key={r.result_id}
                    className="rounded-lg bg-muted/40 px-2.5 py-2 text-xs space-y-1"
                  >
                    <div className="flex items-center gap-2 flex-wrap">
                      <Badge tone={r.passed ? "green" : "red"}>{r.passed ? "pass" : "fail"}</Badge>
                      <span className="font-mono">{r.case_id}</span>
                      <span className="text-muted-foreground">{r.suite}</span>
                      <BasisChips record={r} />
                    </div>
                    <div className="text-xs text-muted-foreground">
                      score {r.score} • {r.duration_sec}s • {epochSecondsStamp(r.created_at)}
                    </div>
                    {r.detail && <p className="text-xs text-muted-foreground">{r.detail}</p>}
                  </div>
                ))}
              </div>
            </StateBoundary>
          </div>
        </SettingsCard>
      </div>

      <p className="text-xs text-muted-foreground">
        Suite case counts are the API&apos;s own tally of registered cases — not results. Pass/fail
        figures only ever come from a run answer (passed/total) or a recorded result row.
      </p>
    </div>
  );
}
