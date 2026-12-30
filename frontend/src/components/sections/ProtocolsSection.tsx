"use client";

import { Hammer, Network, Radio, RefreshCw, Send, Wand2 } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
// ProtocolsSection — the inter-agent + delivery + MoA planes, all previously invisible.
//
// Domains (every value from the real gateway, no mocks):
//   A2A           — /api/protocols/a2a (federation cards, delegation dispatch, registration)
//   Agent messages— /api/threads/{id}/agent-messages (roster, direct/broadcast send, inbox)
//   Deliveries    — /api/scheduled-tasks/* (exactly-once delivery ledger, blueprints, incidents)
//   Input polish  — /api/input-polish (one real pre-send rewrite)
//   MoA           — /api/models/moa + /api/models/moa/run (engine status + one real round,
//                   with the server's evidence_kind rendered verbatim)
//
// Honesty rules on this page:
//   * A2A cards, the roster, the delivery ledger and incident state are PROCESS-LOCAL
//     registries — the UI says so; nothing here is presented as durable storage.
//   * The MoA result shows the server's evidence_kind (real / failed / simulated) and its
//     note as sent; a simulated round is never rendered as model output.
//   * Inbox reads default to mark_as_read=false so viewing never consumes messages.
//   * Failures surface the gateway's detail (the shared API client carries it); an
//     unavailable subsystem renders its real error, never an empty success.
import { useInitialLoad } from "@/components/hooks/use-initial-load";
import {
  DataTablePage,
  PageHeader,
  PageTabs,
  SettingsCard,
  SettingsRow,
  StateBoundary,
} from "@/components/patterns";
import {
  Badge,
  Btn,
  EmptyState,
  ErrorBox,
  Field,
  inputCls,
  Notice,
  SkeletonList,
} from "@/components/ui";
import { errMsg } from "@/lib/http";
import type { MoaRunResult, MoaStatus } from "@/lib/moa";
import { getMoaStatus, runMoaRound } from "@/lib/moa";
import type {
  A2ACapabilityCard,
  A2ADelegation,
  DeliveryRecord,
  RosterAgent,
} from "@/lib/protocols";
import {
  claimTaskDelivery,
  delegateA2ATask,
  getAgentInbox,
  launchScheduledBlueprint,
  listA2ACards,
  listAgentRoster,
  listScheduledBlueprints,
  listTaskDeliveries,
  listTaskIncidents,
  markTaskDelivery,
  polishInput,
  registerA2ACard,
  registerRosterAgent,
  resolveTaskIncident,
  sendAgentMessage,
} from "@/lib/protocols";
import { SectionTabPanel } from "./SectionTabPanel";

type Tone = "green" | "amber" | "gray" | "blue" | "red" | "purple" | "cyan" | "indigo";

function toneFor(value: string): Tone {
  const v = value.toLowerCase();
  if (["available", "completed", "delivered", "succeeded", "ok", "registered", "real"].includes(v))
    return "green";
  if (["busy", "pending", "accepted", "simulated", "working"].includes(v)) return "amber";
  if (["failed", "rejected", "offline", "error", "denied"].includes(v)) return "red";
  return "gray";
}

/** Render any record field honestly: strings/numbers/booleans as text, else "". */
function field(record: Record<string, unknown> | undefined, key: string): string {
  const v = record?.[key];
  if (v === null || v === undefined) return "";
  if (typeof v === "string" || typeof v === "number" || typeof v === "boolean") return String(v);
  return JSON.stringify(v);
}

function parseJsonOrThrow(text: string, what: string): Record<string, unknown> {
  if (!text.trim()) return {};
  try {
    const parsed: unknown = JSON.parse(text);
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
      throw new Error(`${what} must be a JSON object`);
    }
    return parsed as Record<string, unknown>;
  } catch (e) {
    throw new Error(`${what} must be valid JSON — ${e instanceof Error ? e.message : String(e)}`);
  }
}

/* ══ Page shell ═════════════════════════════════════════════════════ */

/**
 * Every domain this page owns, in the order the tab strip shows them. The
 * labels here are the tab labels *and* the panel labels, so the tablist and
 * its panels cannot drift apart.
 */
const PROTOCOL_TABS = [
  { id: "a2a", label: "A2A" },
  { id: "messages", label: "Agent messages" },
  { id: "deliveries", label: "Deliveries" },
  { id: "polish", label: "Input polish" },
  { id: "moa", label: "MoA" },
] as const;

type PanelId = (typeof PROTOCOL_TABS)[number]["id"];

function tabLabel(id: PanelId): string {
  return PROTOCOL_TABS.find((tab) => tab.id === id)?.label ?? id;
}

/** Narrow a `PageTabs` selection back to this page's own tab union. */
function isPanelId(value: string): value is PanelId {
  return PROTOCOL_TABS.some((tab) => tab.id === value);
}

/**
 * One rendered tab panel. `PageTabs` owns the tablist; the page owns the panel.
 *
 * Every panel stays mounted and is only hidden when inactive: each panel owns
 * independent reads that must keep their state (an in-progress form, a fetched
 * inbox, a measured count) across a tab switch. `PageTabs` emits no DOM ids, so
 * each panel is named by its tab label instead.
 */
export function ProtocolsSection() {
  const [panel, setPanel] = useState<PanelId>("a2a");
  const [refreshKey, setRefreshKey] = useState(0);

  const selectPanel = (id: string) => {
    if (isPanelId(id)) setPanel(id);
  };

  return (
    <div className="workspace-section flex-1 min-h-0 overflow-y-auto w-full">
      <div className="mx-auto max-w-6xl space-y-4 px-4 py-5 sm:px-6">
        <PageHeader
          title="Protocols"
          description="A2A federation, agent-to-agent messaging, the scheduled delivery ledger, input polish and Mixture-of-Agents — measured by the gateway, never simulated."
          actions={
            <Btn variant="ghost" onClick={() => setRefreshKey((k) => k + 1)}>
              <RefreshCw className="size-3.5" /> Refresh
            </Btn>
          }
          tabs={
            <PageTabs
              aria-label="Protocols domains"
              items={PROTOCOL_TABS.map((tab) => ({ id: tab.id, label: tab.label }))}
              value={panel}
              onChange={selectPanel}
            />
          }
        />

        <SectionTabPanel
          label={tabLabel("a2a")}
          active={panel === "a2a"}
          className="space-y-4 focus-visible:outline-none"
        >
          <A2APanel refreshKey={refreshKey} />
        </SectionTabPanel>
        <SectionTabPanel
          label={tabLabel("messages")}
          active={panel === "messages"}
          className="space-y-4 focus-visible:outline-none"
        >
          <MessagesPanel refreshKey={refreshKey} />
        </SectionTabPanel>
        <SectionTabPanel
          label={tabLabel("deliveries")}
          active={panel === "deliveries"}
          className="space-y-4 focus-visible:outline-none"
        >
          <DeliveriesPanel refreshKey={refreshKey} />
        </SectionTabPanel>
        <SectionTabPanel
          label={tabLabel("polish")}
          active={panel === "polish"}
          className="space-y-4 focus-visible:outline-none"
        >
          <PolishPanel />
        </SectionTabPanel>
        <SectionTabPanel
          label={tabLabel("moa")}
          active={panel === "moa"}
          className="space-y-4 focus-visible:outline-none"
        >
          <MoaPanel refreshKey={refreshKey} />
        </SectionTabPanel>
      </div>
    </div>
  );
}

/* ══ A2A ═══════════════════════════════════════════════════════════ */

function A2APanel(_props: { refreshKey: number }) {
  const [cards, setCards] = useState<A2ACapabilityCard[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [skillFilter, setSkillFilter] = useState("");
  const [notice, setNotice] = useState<string | null>(null);
  const [showRegister, setShowRegister] = useState(false);
  const [cardForm, setCardForm] = useState({
    agent_id: "",
    name: "",
    description: "",
    skills: "",
    availability: "available",
    endpoint_url: "",
  });
  const [delegateForm, setDelegateForm] = useState({
    target_agent_id: "",
    task_objective: "",
    context_data: "",
    deadline_seconds: "120",
  });
  const [delegation, setDelegation] = useState<A2ADelegation | null>(null);
  const [delegateError, setDelegateError] = useState<string | null>(null);
  const [registerError, setRegisterError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      setCards(await listA2ACards(skillFilter.trim() || undefined));
      setError(null);
    } catch (e) {
      setError(errMsg(e));
    } finally {
      setLoading(false);
    }
  }, [skillFilter]);

  useInitialLoad(load);

  const registerCard = async () => {
    setBusy(true);
    setRegisterError(null);
    try {
      const res = await registerA2ACard({
        agent_id: cardForm.agent_id.trim(),
        name: cardForm.name.trim(),
        description: cardForm.description.trim(),
        skills: cardForm.skills
          .split(",")
          .map((s) => s.trim())
          .filter(Boolean),
        availability: cardForm.availability,
        endpoint_url: cardForm.endpoint_url.trim() || null,
      });
      setNotice(`Card registered (${res.status}): ${res.card.agent_id}`);
      setShowRegister(false);
      await load();
    } catch (e) {
      // A failed write is its own error: sharing the registry read's error box
      // replaced a successfully-read card list with the registration failure.
      setRegisterError(errMsg(e));
    } finally {
      setBusy(false);
    }
  };

  const delegate = async () => {
    setBusy(true);
    setDelegateError(null);
    try {
      const result = await delegateA2ATask({
        target_agent_id: delegateForm.target_agent_id.trim(),
        task_objective: delegateForm.task_objective.trim(),
        context_data: parseJsonOrThrow(delegateForm.context_data, "Context data"),
        deadline_seconds: Number(delegateForm.deadline_seconds) || 120,
      });
      setDelegation(result);
    } catch (e) {
      setDelegateError(errMsg(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="space-y-4">
      {notice && <Notice message={notice} />}

      <SettingsCard
        title="Capability registry"
        description="Federation cards registered with this gateway process. The registry is in-process state, not durable storage."
      >
        <div className="flex flex-wrap items-end gap-2 py-3">
          <Field label="Skill filter" hint="Exact skill string the registry filters on.">
            <input
              className={inputCls}
              value={skillFilter}
              onChange={(e) => setSkillFilter(e.target.value)}
              placeholder="research"
            />
          </Field>
          <Btn variant="ghost" onClick={() => void load()}>
            <RefreshCw className="size-3.5" /> Reload
          </Btn>
          <Btn variant="ghost" onClick={() => setShowRegister((v) => !v)}>
            <Network className="size-3.5" /> Register card
          </Btn>
        </div>

        {showRegister && (
          <div className="space-y-2 py-3">
            <div className="text-xs font-semibold text-agent-ink-secondary">
              Register a capability card
            </div>
            <div className="grid gap-2 md:grid-cols-2">
              <Field label="Agent id" hint="Unique in the federation registry.">
                <input
                  className={inputCls}
                  value={cardForm.agent_id}
                  onChange={(e) => setCardForm({ ...cardForm, agent_id: e.target.value })}
                />
              </Field>
              <Field label="Name">
                <input
                  className={inputCls}
                  value={cardForm.name}
                  onChange={(e) => setCardForm({ ...cardForm, name: e.target.value })}
                />
              </Field>
              <Field label="Description">
                <input
                  className={inputCls}
                  value={cardForm.description}
                  onChange={(e) => setCardForm({ ...cardForm, description: e.target.value })}
                />
              </Field>
              <Field label="Skills" hint="Comma separated.">
                <input
                  className={inputCls}
                  value={cardForm.skills}
                  onChange={(e) => setCardForm({ ...cardForm, skills: e.target.value })}
                />
              </Field>
              <Field
                label="Availability"
                hint="available | busy | offline — the server stores what you send."
              >
                <input
                  className={inputCls}
                  value={cardForm.availability}
                  onChange={(e) => setCardForm({ ...cardForm, availability: e.target.value })}
                />
              </Field>
              <Field label="Endpoint URL (optional)">
                <input
                  className={inputCls}
                  value={cardForm.endpoint_url}
                  onChange={(e) => setCardForm({ ...cardForm, endpoint_url: e.target.value })}
                />
              </Field>
            </div>
            <Btn
              disabled={busy || !cardForm.agent_id || !cardForm.name}
              onClick={() => void registerCard()}
            >
              Register
            </Btn>
            {registerError && (
              <ErrorBox
                message={`Registration failed: ${registerError}`}
                onRetry={() => void registerCard()}
              />
            )}
          </div>
        )}

        <div className="py-3">
          <StateBoundary
            loading={loading && cards.length === 0}
            error={error ? `A2A registry: ${error}` : null}
            empty={!loading && cards.length === 0}
            emptyState={
              <EmptyState
                title="No capability cards"
                hint="The in-process A2A registry returned nothing for this filter."
              />
            }
            skeleton={<SkeletonList rows={3} />}
            onRetry={() => void load()}
          >
            <div className="grid gap-2 md:grid-cols-2">
              {cards.map((card) => (
                <div
                  key={card.agent_id}
                  className="rounded-xl border border-agent-line-subtle bg-agent-surface-panel p-3 text-xs"
                >
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="font-semibold text-agent-ink-primary">
                      {card.name || card.agent_id}
                    </span>
                    <Badge tone={toneFor(card.availability)}>{card.availability}</Badge>
                    <span className="text-agent-ink-secondary">
                      {card.agent_id} · v{card.version}
                    </span>
                  </div>
                  <p className="mt-1">{card.description}</p>
                  <p className="text-agent-ink-secondary">
                    skills: {card.skills.length ? card.skills.join(", ") : "none declared"}
                  </p>
                  <p className="text-agent-ink-secondary">
                    protocols: {card.supported_protocols.join(", ")} · auth {card.auth_mode}
                  </p>
                  {card.endpoint_url && (
                    <p className="text-agent-ink-secondary">endpoint: {card.endpoint_url}</p>
                  )}
                </div>
              ))}
            </div>
          </StateBoundary>
        </div>
      </SettingsCard>

      <SettingsCard title="Delegate a task (real dispatch)">
        <div className="grid gap-2 py-3 md:grid-cols-2">
          <Field
            label="Target agent id"
            hint="Must match a registered card; unknown targets answer 400/404 with the registry's reason."
          >
            <input
              className={inputCls}
              value={delegateForm.target_agent_id}
              onChange={(e) =>
                setDelegateForm({ ...delegateForm, target_agent_id: e.target.value })
              }
            />
          </Field>
          <Field label="Deadline (seconds)">
            <input
              className={inputCls}
              value={delegateForm.deadline_seconds}
              onChange={(e) =>
                setDelegateForm({ ...delegateForm, deadline_seconds: e.target.value })
              }
            />
          </Field>
        </div>
        <div className="py-3">
          <Field label="Task objective">
            <input
              className={inputCls}
              value={delegateForm.task_objective}
              onChange={(e) => setDelegateForm({ ...delegateForm, task_objective: e.target.value })}
            />
          </Field>
        </div>
        <div className="py-3">
          <Field label="Context data (JSON object, optional)">
            <textarea
              className={inputCls}
              rows={2}
              value={delegateForm.context_data}
              onChange={(e) => setDelegateForm({ ...delegateForm, context_data: e.target.value })}
            />
          </Field>
        </div>
        <div className="py-3">
          <Btn
            disabled={busy || !delegateForm.target_agent_id || !delegateForm.task_objective}
            onClick={() => void delegate()}
          >
            <Send className="size-3.5" /> Dispatch
          </Btn>
        </div>
        {delegateError && (
          <div className="py-3">
            <ErrorBox
              message={`Delegation failed: ${delegateError}`}
              onRetry={() => setDelegateError(null)}
            />
          </div>
        )}
        {delegation && (
          <div className="space-y-1 py-3 text-xs">
            <div className="flex items-center gap-2">
              <Badge tone={toneFor(delegation.status)}>{delegation.status}</Badge>
              <span className="text-agent-ink-secondary">
                {delegation.request_id} · {delegation.execution_seconds}s
              </span>
            </div>
            {delegation.error && <p className="text-agent-status-error">{delegation.error}</p>}
            {delegation.deliverable !== null && (
              <pre className="whitespace-pre-wrap break-words">
                {JSON.stringify(delegation.deliverable, null, 2)}
              </pre>
            )}
            {delegation.evidence.length > 0 && (
              <ul className="list-disc pl-4 text-agent-ink-secondary">
                {delegation.evidence.map((e) => (
                  <li key={e}>{e}</li>
                ))}
              </ul>
            )}
          </div>
        )}
      </SettingsCard>
    </div>
  );
}

/* ══ Agent messages ════════════════════════════════════════════════ */

function MessagesPanel(_props: { refreshKey: number }) {
  const [threadId, setThreadId] = useState("");
  const [roster, setRoster] = useState<{ agents: RosterAgent[]; count: number } | null>(null);
  const [rosterLoading, setRosterLoading] = useState(false);
  const [rosterError, setRosterError] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [registerForm, setRegisterForm] = useState({ name: "", role: "worker", status: "idle" });
  const [sendForm, setSendForm] = useState({
    sender_name: "",
    receiver_name: "",
    content: "",
    mode: "auto",
    kind: "message",
  });
  const [inboxAgent, setInboxAgent] = useState("");
  const [markRead, setMarkRead] = useState(false);
  const [inbox, setInbox] = useState<{
    messages: Array<Record<string, unknown>>;
    count: number;
  } | null>(null);
  const [inboxLoading, setInboxLoading] = useState(false);
  const [inboxError, setInboxError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  /** Bumped per roster read so a slow answer for an older thread id is dropped. */
  const rosterReadRef = useRef(0);

  const loadRoster = useCallback(async () => {
    const id = threadId.trim();
    const read = ++rosterReadRef.current;
    if (!id) {
      setRoster(null);
      setRosterError(null);
      setRosterLoading(false);
      return;
    }
    setRosterLoading(true);
    try {
      const next = await listAgentRoster(id);
      if (read !== rosterReadRef.current) return; // a newer id is already being read
      setRoster(next);
      setRosterError(null);
    } catch (e) {
      if (read !== rosterReadRef.current) return;
      setRosterError(errMsg(e));
    } finally {
      if (read === rosterReadRef.current) setRosterLoading(false);
    }
  }, [threadId]);

  // Typing an id is not a request to read it on every keystroke: wait for a
  // pause, and drop any answer a later id superseded. The Load roster button
  // still reads immediately.
  useEffect(() => {
    const timer = window.setTimeout(() => {
      void loadRoster();
    }, 350);
    return () => window.clearTimeout(timer);
  }, [loadRoster]);

  const register = async () => {
    setBusy(true);
    setActionError(null);
    try {
      const agent = await registerRosterAgent(threadId.trim(), {
        name: registerForm.name.trim(),
        role: registerForm.role.trim() || "worker",
        status: registerForm.status.trim() || "idle",
      });
      setNotice(`Registered ${agent.name} (${agent.role}, ${agent.status})`);
      await loadRoster();
    } catch (e) {
      setActionError(errMsg(e));
    } finally {
      setBusy(false);
    }
  };

  const send = async () => {
    setBusy(true);
    setActionError(null);
    try {
      const res = await sendAgentMessage(threadId.trim(), {
        sender_name: sendForm.sender_name.trim(),
        receiver_name: sendForm.receiver_name.trim(),
        content: sendForm.content,
        mode: sendForm.mode,
        kind: sendForm.kind,
      });
      setNotice(`Message ${res.status}`);
      await loadRoster();
    } catch (e) {
      setActionError(errMsg(e));
    } finally {
      setBusy(false);
    }
  };

  const openInbox = async () => {
    setBusy(true);
    setInboxLoading(true);
    setInboxError(null);
    try {
      setInbox(await getAgentInbox(threadId.trim(), inboxAgent.trim(), markRead));
    } catch (e) {
      setInboxError(errMsg(e));
    } finally {
      setInboxLoading(false);
      setBusy(false);
    }
  };

  return (
    <div className="space-y-4">
      <p className="text-xs text-agent-ink-secondary">
        The roster and mailboxes are process-local in-memory state (single worker by design) —
        restarting the gateway clears them. Access is owner-checked per thread.
      </p>
      {notice && <Notice message={notice} />}
      {actionError && (
        <ErrorBox message={`Agent messages: ${actionError}`} onRetry={() => setActionError(null)} />
      )}

      <SettingsCard
        title={roster ? `Roster (${roster.count})` : "Roster"}
        description="Agents registered in the current thread's process-local roster."
      >
        <div className="flex flex-wrap items-end gap-2 py-3">
          <Field label="Thread id" hint="Required — messaging is thread-scoped and owner-checked.">
            <input
              className={inputCls}
              value={threadId}
              onChange={(e) => setThreadId(e.target.value)}
              placeholder="thread-1"
            />
          </Field>
          <Btn variant="ghost" onClick={() => void loadRoster()}>
            <RefreshCw className="size-3.5" /> Load roster
          </Btn>
        </div>
        {(roster !== null || rosterError !== null || rosterLoading) && (
          <div className="py-3">
            <DataTablePage
              caption="Thread roster"
              columns={[
                { id: "name", header: "Name", cell: (agent) => agent.name },
                { id: "role", header: "Role", cell: (agent) => agent.role },
                {
                  id: "status",
                  header: "Status",
                  cell: (agent) => <Badge tone={toneFor(agent.status)}>{agent.status}</Badge>,
                },
              ]}
              rows={roster?.agents ?? []}
              rowKey={(agent) => agent.name}
              empty={
                <EmptyState
                  title="No agents in this thread's roster"
                  hint="Register one below, or let a send auto-register its sender."
                />
              }
              loading={rosterLoading}
              error={rosterError}
              onRetry={() => void loadRoster()}
            />
          </div>
        )}
      </SettingsCard>

      <div className="grid gap-4 md:grid-cols-2">
        <SettingsCard title="Register an agent">
          <div className="space-y-2 py-3">
            <Field label="Name" hint="1-64 chars: letters, digits, _ and - (server rule).">
              <input
                className={inputCls}
                value={registerForm.name}
                onChange={(e) => setRegisterForm({ ...registerForm, name: e.target.value })}
              />
            </Field>
            <Field label="Role">
              <input
                className={inputCls}
                value={registerForm.role}
                onChange={(e) => setRegisterForm({ ...registerForm, role: e.target.value })}
              />
            </Field>
            <Field
              label="Status"
              hint="idle | busy | completed — the server rejects anything else with 422."
            >
              <input
                className={inputCls}
                value={registerForm.status}
                onChange={(e) => setRegisterForm({ ...registerForm, status: e.target.value })}
              />
            </Field>
            <Btn
              disabled={busy || !threadId.trim() || !registerForm.name.trim()}
              onClick={() => void register()}
            >
              Register
            </Btn>
          </div>
        </SettingsCard>

        <SettingsCard title="Send a message">
          <div className="grid gap-2 py-3 md:grid-cols-2">
            <Field label="Sender name">
              <input
                className={inputCls}
                value={sendForm.sender_name}
                onChange={(e) => setSendForm({ ...sendForm, sender_name: e.target.value })}
              />
            </Field>
            <Field label="Receiver name" hint='Use "all" to broadcast.'>
              <input
                className={inputCls}
                value={sendForm.receiver_name}
                onChange={(e) => setSendForm({ ...sendForm, receiver_name: e.target.value })}
              />
            </Field>
            <Field label="Mode" hint="auto | steer | follow_up (server enum).">
              <input
                className={inputCls}
                value={sendForm.mode}
                onChange={(e) => setSendForm({ ...sendForm, mode: e.target.value })}
              />
            </Field>
            <Field label="Kind" hint="Server-side MESSAGE_KINDS; unknown kinds answer 422.">
              <input
                className={inputCls}
                value={sendForm.kind}
                onChange={(e) => setSendForm({ ...sendForm, kind: e.target.value })}
              />
            </Field>
          </div>
          <div className="py-3">
            <Field label="Content">
              <textarea
                className={inputCls}
                rows={2}
                value={sendForm.content}
                onChange={(e) => setSendForm({ ...sendForm, content: e.target.value })}
              />
            </Field>
          </div>
          <div className="py-3">
            <Btn
              disabled={
                busy ||
                !threadId.trim() ||
                !sendForm.sender_name.trim() ||
                !sendForm.receiver_name.trim() ||
                !sendForm.content
              }
              onClick={() => void send()}
            >
              <Send className="size-3.5" /> Send
            </Btn>
          </div>
        </SettingsCard>
      </div>

      <SettingsCard title="Inbox">
        <div className="flex flex-wrap items-end gap-2 py-3">
          <Field label="Agent name">
            <input
              className={inputCls}
              value={inboxAgent}
              onChange={(e) => setInboxAgent(e.target.value)}
            />
          </Field>
          <Btn
            variant="ghost"
            disabled={busy || !threadId.trim() || !inboxAgent.trim()}
            onClick={() => void openInbox()}
          >
            <Radio className="size-3.5" /> Fetch inbox
          </Btn>
        </div>
        <SettingsRow
          label="Mark as read"
          description="Off by default — viewing never consumes messages."
        >
          <input
            type="checkbox"
            checked={markRead}
            onChange={(e) => setMarkRead(e.target.checked)}
            className="size-3.5"
          />
        </SettingsRow>
        <div className="py-3">
          <StateBoundary
            loading={inboxLoading}
            error={inboxError}
            empty={inbox !== null && inbox.messages.length === 0}
            emptyState={
              <EmptyState
                title="Inbox empty"
                hint="No messages were returned for this agent — a measurement, not a delivery guarantee."
              />
            }
            skeleton={<SkeletonList rows={2} />}
            onRetry={() => void openInbox()}
          >
            {inbox && inbox.messages.length > 0 && (
              <ul className="space-y-1.5 text-xs">
                {inbox.messages.map((m, i) => (
                  <li
                    key={field(m, "id") || i}
                    className="rounded-lg border border-agent-line-subtle px-2 py-1.5"
                  >
                    <div className="flex flex-wrap gap-2 text-agent-ink-secondary">
                      <span>
                        {field(m, "sender_name") || field(m, "sender")} →{" "}
                        {field(m, "receiver_name") || field(m, "receiver")}
                      </span>
                      <Badge tone={toneFor(field(m, "kind") || "message")}>
                        {field(m, "kind") || "message"}
                      </Badge>
                      <span>{field(m, "created_at")}</span>
                    </div>
                    <p>{field(m, "content")}</p>
                  </li>
                ))}
              </ul>
            )}
          </StateBoundary>
        </div>
      </SettingsCard>
    </div>
  );
}

/* ══ Deliveries / blueprints / incidents ═══════════════════════════ */

function DeliveriesPanel(_props: { refreshKey: number }) {
  const [taskId, setTaskId] = useState("");
  const [deliveries, setDeliveries] = useState<{
    deliveries: DeliveryRecord[];
    count: number;
  } | null>(null);
  const [deliveriesLoading, setDeliveriesLoading] = useState(false);
  const [deliveriesError, setDeliveriesError] = useState<string | null>(null);
  const [incidents, setIncidents] = useState<Array<Record<string, unknown>>>([]);
  const [incidentsLoading, setIncidentsLoading] = useState(false);
  const [incidentsError, setIncidentsError] = useState<string | null>(null);
  const [blueprints, setBlueprints] = useState<Array<Record<string, unknown>>>([]);
  const [blueprintsLoading, setBlueprintsLoading] = useState(true);
  const [blueprintsError, setBlueprintsError] = useState<string | null>(null);
  const [unresolvedOnly, setUnresolvedOnly] = useState(true);
  const [claimOccurrence, setClaimOccurrence] = useState("");
  const [markForm, setMarkForm] = useState({
    occurrence_id: "",
    status: "delivered",
    channel: "",
    artifact_ref: "",
    error: "",
  });
  const [blueprintValues, setBlueprintValues] = useState("{}");
  const [actionError, setActionError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const loadBlueprints = useCallback(async () => {
    setBlueprintsLoading(true);
    try {
      setBlueprints(await listScheduledBlueprints());
      setBlueprintsError(null);
    } catch (e) {
      setBlueprintsError(errMsg(e));
    } finally {
      setBlueprintsLoading(false);
    }
  }, []);

  /** Bumped per task-scoped read so a slow answer for an older id is dropped. */
  const taskReadRef = useRef(0);

  /**
   * Re-read the task-scoped plane (deliveries + incidents) as one generation.
   * Both reads answer for the same task id, so a late pair from a previous id
   * must not overwrite the current one.
   */
  const readTask = useCallback(async () => {
    const id = taskId.trim();
    const read = ++taskReadRef.current;
    if (!id) {
      setDeliveries(null);
      setDeliveriesError(null);
      setIncidents([]);
      setIncidentsError(null);
      setDeliveriesLoading(false);
      setIncidentsLoading(false);
      return;
    }
    setDeliveriesLoading(true);
    setIncidentsLoading(true);
    const [nextDeliveries, nextIncidents] = await Promise.allSettled([
      listTaskDeliveries(id),
      listTaskIncidents(id, unresolvedOnly),
    ]);
    if (read !== taskReadRef.current) return; // a newer id is already being read
    if (nextDeliveries.status === "fulfilled") {
      setDeliveries(nextDeliveries.value);
      setDeliveriesError(null);
    } else {
      setDeliveriesError(errMsg(nextDeliveries.reason));
    }
    if (nextIncidents.status === "fulfilled") {
      setIncidents(nextIncidents.value.incidents);
      setIncidentsError(null);
    } else {
      setIncidentsError(errMsg(nextIncidents.reason));
    }
    setDeliveriesLoading(false);
    setIncidentsLoading(false);
  }, [taskId, unresolvedOnly]);

  useInitialLoad(loadBlueprints);

  // Typing a task id is not a request to read it on every keystroke: wait for
  // a pause, and drop any answer a later id superseded. The Load button and
  // the claim/mark actions still read immediately.
  useEffect(() => {
    const timer = window.setTimeout(() => {
      void readTask();
    }, 350);
    return () => window.clearTimeout(timer);
  }, [readTask]);

  /** Re-read every delivery-plane read, as the single baseline `load` did. */
  const reload = useCallback(async () => {
    await Promise.all([loadBlueprints(), readTask()]);
  }, [loadBlueprints, readTask]);

  // The ledger header must not print a bare "0" for a state that was never
  // measured. An error is checked first: a failed read outranks the last good
  // value, because a stale count beside a visible error is the more misleading
  // of the two.
  const deliveryCountState = !taskId.trim()
    ? "no task selected"
    : deliveriesError
      ? "not read"
      : deliveries
        ? "measured"
        : "loading";
  const deliveryCountLabel =
    deliveryCountState === "measured"
      ? String(deliveries?.count ?? 0)
      : deliveryCountState === "loading"
        ? "loading…"
        : deliveryCountState;

  const claim = async () => {
    setBusy(true);
    setActionError(null);
    try {
      const res = await claimTaskDelivery(taskId.trim(), claimOccurrence.trim());
      setNotice(
        res.is_new
          ? "Delivery claimed (new record created)."
          : "Delivery already existed — claim is idempotent.",
      );
      await reload();
    } catch (e) {
      setActionError(errMsg(e));
    } finally {
      setBusy(false);
    }
  };

  const mark = async () => {
    setBusy(true);
    setActionError(null);
    try {
      const rec = await markTaskDelivery(taskId.trim(), markForm.occurrence_id.trim(), {
        status: markForm.status,
        channel: markForm.channel.trim() || null,
        artifact_ref: markForm.artifact_ref.trim() || null,
        error: markForm.error.trim() || null,
      });
      setNotice(`Delivery marked ${field(rec, "status") || markForm.status}.`);
      await reload();
    } catch (e) {
      setActionError(errMsg(e));
    } finally {
      setBusy(false);
    }
  };

  const launch = async (id: string) => {
    setBusy(true);
    setActionError(null);
    try {
      const job = await launchScheduledBlueprint(
        id,
        parseJsonOrThrow(blueprintValues, "Blueprint values"),
      );
      setNotice(
        `Blueprint ${id} launched as job ${field(job, "id") || "(id not reported)"} (${field(job, "cron_expression") || "cron not reported"}).`,
      );
    } catch (e) {
      setActionError(errMsg(e));
    } finally {
      setBusy(false);
    }
  };

  const resolve = async (id: string) => {
    setBusy(true);
    setActionError(null);
    try {
      await resolveTaskIncident(id);
      setNotice(`Incident ${id} resolved.`);
      await reload();
    } catch (e) {
      setActionError(errMsg(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="space-y-4">
      <p className="text-xs text-agent-ink-secondary">
        The delivery ledger and incident tracker are in-process state recorded by this gateway
        process — the exactly-once claim/mark protocol is real, the storage is not durable.
      </p>
      {notice && <Notice message={notice} />}
      {actionError && (
        <ErrorBox message={`Deliveries: ${actionError}`} onRetry={() => setActionError(null)} />
      )}

      <SettingsCard title="Audit a task">
        <div className="flex flex-wrap items-end gap-2 py-3">
          <Field
            label="Task id"
            hint="Scheduled task whose deliveries/incidents you want to audit."
          >
            <input
              className={inputCls}
              value={taskId}
              onChange={(e) => setTaskId(e.target.value)}
              placeholder="task-1"
            />
          </Field>
          <Btn variant="ghost" onClick={() => void reload()}>
            <RefreshCw className="size-3.5" /> Load
          </Btn>
        </div>
        <SettingsRow
          label="Unresolved incidents only"
          description="Filters the incident read to entries the gateway has not marked resolved."
        >
          <input
            type="checkbox"
            checked={unresolvedOnly}
            onChange={(e) => setUnresolvedOnly(e.target.checked)}
            className="size-3.5"
          />
        </SettingsRow>
      </SettingsCard>

      <SettingsCard title="Delivery ledger">
        <div className="py-3" data-delivery-count-state={deliveryCountState}>
          {/* Three different states used to render the same measured-looking "0":
              no task id entered yet, a request that failed, and a server that really
              said zero. Only the third is a measurement. */}
          <DataTablePage
            caption={`Delivery ledger (${deliveryCountLabel})`}
            columns={[
              {
                id: "occurrence",
                header: "Occurrence",
                cell: (d) => field(d, "occurrence_id") || "—",
              },
              {
                id: "status",
                header: "Status",
                cell: (d) => (
                  <Badge tone={toneFor(field(d, "status") || "pending")}>
                    {field(d, "status") || "pending"}
                  </Badge>
                ),
              },
              { id: "channel", header: "Channel", cell: (d) => field(d, "channel") || "—" },
              { id: "artifact", header: "Artifact", cell: (d) => field(d, "artifact_ref") || "—" },
              {
                id: "error",
                header: "Error",
                cell: (d) => (
                  <span className="text-agent-status-error">{field(d, "error") || "—"}</span>
                ),
              },
            ]}
            rows={deliveries?.deliveries ?? []}
            rowKey={(d) => field(d, "occurrence_id") || JSON.stringify(d)}
            empty={
              deliveries ? (
                <EmptyState
                  title="No delivery records for this task"
                  hint="Claim an occurrence below to create the first record."
                />
              ) : null
            }
            loading={deliveriesLoading}
            error={deliveriesError}
            onRetry={() => void readTask()}
          />
        </div>
        <div className="grid gap-2 py-3 md:grid-cols-2">
          <Field
            label="Claim occurrence id"
            hint="POST claim creates the record once; repeating it is idempotent."
          >
            <input
              className={inputCls}
              value={claimOccurrence}
              onChange={(e) => setClaimOccurrence(e.target.value)}
            />
          </Field>
          <div className="flex items-end">
            <Btn
              disabled={busy || !taskId.trim() || !claimOccurrence.trim()}
              onClick={() => void claim()}
            >
              Claim
            </Btn>
          </div>
        </div>
        <div className="grid gap-2 py-3 md:grid-cols-2">
          <Field label="Mark occurrence id">
            <input
              className={inputCls}
              value={markForm.occurrence_id}
              onChange={(e) => setMarkForm({ ...markForm, occurrence_id: e.target.value })}
            />
          </Field>
          <Field
            label="Status"
            hint="delivered | failed | skipped | pending (server enum; anything else is 422)."
          >
            <input
              className={inputCls}
              value={markForm.status}
              onChange={(e) => setMarkForm({ ...markForm, status: e.target.value })}
            />
          </Field>
          <Field label="Channel (optional)">
            <input
              className={inputCls}
              value={markForm.channel}
              onChange={(e) => setMarkForm({ ...markForm, channel: e.target.value })}
            />
          </Field>
          <Field label="Artifact ref (optional)">
            <input
              className={inputCls}
              value={markForm.artifact_ref}
              onChange={(e) => setMarkForm({ ...markForm, artifact_ref: e.target.value })}
            />
          </Field>
          <Field label="Error (optional, recorded verbatim)">
            <input
              className={inputCls}
              value={markForm.error}
              onChange={(e) => setMarkForm({ ...markForm, error: e.target.value })}
            />
          </Field>
          <div className="flex items-end">
            <Btn
              disabled={busy || !taskId.trim() || !markForm.occurrence_id.trim()}
              onClick={() => void mark()}
            >
              Mark delivery
            </Btn>
          </div>
        </div>
      </SettingsCard>

      <SettingsCard
        title={blueprintsLoading ? "Blueprints" : `Blueprints (${blueprints.length})`}
        description="Blueprint store for this gateway process."
      >
        <div className="py-3">
          <Field
            label="Launch values (JSON object)"
            hint="Rendered into the cron job the blueprint defines."
          >
            <textarea
              className={inputCls}
              rows={2}
              value={blueprintValues}
              onChange={(e) => setBlueprintValues(e.target.value)}
            />
          </Field>
        </div>
        <div className="py-3">
          <StateBoundary
            loading={blueprintsLoading}
            error={blueprintsError}
            empty={!blueprintsLoading && blueprints.length === 0}
            emptyState={
              <EmptyState
                title="No blueprints registered"
                hint="The blueprint store is empty in this process."
              />
            }
            skeleton={<SkeletonList rows={2} />}
            onRetry={() => void loadBlueprints()}
          >
            <ul className="space-y-1.5 text-xs">
              {blueprints.map((b, i) => (
                <li
                  key={field(b, "id") || i}
                  className="flex flex-wrap items-center gap-2 rounded-lg border border-agent-line-subtle px-2 py-1.5"
                >
                  <span className="font-semibold">{field(b, "id") || "(no id)"}</span>
                  <span className="text-agent-ink-secondary">
                    {field(b, "name") || field(b, "description")}
                  </span>
                  <Btn variant="ghost" disabled={busy} onClick={() => void launch(field(b, "id"))}>
                    <Hammer className="size-3.5" /> Launch
                  </Btn>
                </li>
              ))}
            </ul>
          </StateBoundary>
        </div>
      </SettingsCard>

      <SettingsCard
        title={incidentsLoading ? "Incidents" : `Incidents (${incidents.length})`}
        description="Incident tracker for the selected task, recorded by this gateway process."
      >
        <div className="py-3">
          <StateBoundary
            loading={incidentsLoading}
            error={incidentsError}
            empty={!incidentsLoading && incidents.length === 0}
            emptyState={
              <EmptyState
                title="No incidents recorded"
                hint={
                  unresolvedOnly
                    ? "No unresolved incidents for this task in this process."
                    : "No incidents at all for this task in this process."
                }
              />
            }
            skeleton={<SkeletonList rows={2} />}
            onRetry={() => void readTask()}
          >
            <ul className="space-y-1.5 text-xs">
              {incidents.map((inc, i) => (
                <li
                  key={field(inc, "incident_id") || i}
                  className="flex flex-wrap items-center gap-2 rounded-lg border border-agent-line-subtle px-2 py-1.5"
                >
                  <span className="font-semibold">{field(inc, "incident_id") || "(no id)"}</span>
                  <Badge tone={field(inc, "resolved") === "true" ? "green" : "red"}>
                    {field(inc, "resolved") === "true" ? "resolved" : "unresolved"}
                  </Badge>
                  <span className="text-agent-ink-secondary">
                    {field(inc, "kind") || field(inc, "error")}
                  </span>
                  <Btn
                    variant="ghost"
                    disabled={busy}
                    onClick={() => void resolve(field(inc, "incident_id"))}
                  >
                    Resolve
                  </Btn>
                </li>
              ))}
            </ul>
          </StateBoundary>
        </div>
      </SettingsCard>
    </div>
  );
}

/* ══ Input polish ══════════════════════════════════════════════════ */

function PolishPanel() {
  const [text, setText] = useState("");
  const [locale, setLocale] = useState("");
  const [result, setResult] = useState<{ rewritten_text: string; changed: boolean } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const run = async () => {
    setBusy(true);
    setError(null);
    try {
      setResult(await polishInput(text, { locale: locale.trim() || null }));
    } catch (e) {
      setError(errMsg(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <SettingsCard
      title="Polish a draft"
      description="A real model call rewrites the draft before sending (intent, entities, paths and any leading slash command are preserved). The result is the model's output or an error — never a canned suggestion."
    >
      <div className="space-y-2 py-3">
        <Field label="Draft text">
          <textarea
            className={inputCls}
            rows={4}
            value={text}
            onChange={(e) => setText(e.target.value)}
          />
        </Field>
        <Field label="Locale hint (optional)">
          <input
            className={inputCls}
            value={locale}
            onChange={(e) => setLocale(e.target.value)}
            placeholder="en-US"
          />
        </Field>
        <Btn disabled={busy || !text.trim()} onClick={() => void run()}>
          <Wand2 className="size-3.5" /> {busy ? "Polishing…" : "Polish draft"}
        </Btn>
      </div>
      {error && (
        <div className="py-3">
          <ErrorBox message={`Input polish failed: ${error}`} onRetry={() => setError(null)} />
        </div>
      )}
      {result && (
        <div className="space-y-1.5 py-3 text-xs">
          <div className="flex items-center gap-2">
            <Badge tone={result.changed ? "green" : "gray"}>
              {result.changed ? "model changed the draft" : "model left it as-is"}
            </Badge>
          </div>
          <pre className="whitespace-pre-wrap break-words">
            {result.rewritten_text || "(the model returned an empty rewrite)"}
          </pre>
        </div>
      )}
    </SettingsCard>
  );
}

/* ══ MoA ═══════════════════════════════════════════════════════════ */

function evidenceTone(kind: string): Tone {
  if (kind === "real") return "green";
  if (kind === "simulated") return "amber";
  if (kind === "failed") return "red";
  return "gray";
}

function MoaPanel(_props: { refreshKey: number }) {
  const [status, setStatus] = useState<MoaStatus | null>(null);
  const [statusError, setStatusError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [prompt, setPrompt] = useState("");
  const [modelsInput, setModelsInput] = useState("");
  const [run, setRun] = useState<MoaRunResult | null>(null);
  const [runError, setRunError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      setStatus(await getMoaStatus());
      setStatusError(null);
    } catch (e) {
      setStatusError(errMsg(e));
    } finally {
      setLoading(false);
    }
  }, []);

  useInitialLoad(load);

  const candidateModels = modelsInput
    .split(",")
    .map((m) => m.trim())
    .filter(Boolean);

  const runRound = async () => {
    setBusy(true);
    setRunError(null);
    try {
      setRun(await runMoaRound({ prompt, candidate_models: candidateModels }));
    } catch (e) {
      setRunError(errMsg(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="space-y-4">
      <SettingsCard
        title="Mixture-of-Agents"
        description="Engine status as reported by the gateway's capability registry."
      >
        <div className="py-3">
          <StateBoundary
            loading={loading && !status}
            error={statusError ? `MoA status unavailable: ${statusError}` : null}
            skeleton={<SkeletonList rows={3} />}
            onRetry={() => void load()}
          >
            {status && (
              <div className="space-y-1.5 text-xs">
                <div className="flex flex-wrap items-center gap-2">
                  <span className="font-semibold text-agent-ink-primary">Mixture-of-Agents</span>
                  {status.engine_error ? (
                    <Badge tone="red">capability registry: {status.engine_error}</Badge>
                  ) : (
                    <Badge tone={status.engine ? "green" : "amber"}>
                      {status.engine ? "engine registered" : "engine entry unavailable"}
                    </Badge>
                  )}
                  {status.tool["registered"] === true ? (
                    <Badge tone="green">tool {field(status.tool, "name")} registered</Badge>
                  ) : (
                    <Badge tone="amber">
                      tool {field(status.tool, "name") || "moa_multi_model_reasoning"} not
                      registered
                      {status.tool["error"] ? ` (${field(status.tool, "error")})` : ""}
                    </Badge>
                  )}
                </div>
                {status.command ? (
                  <p className="text-agent-ink-secondary">
                    command {field(status.command, "command")} · handler{" "}
                    {status.command["handler_available"] === true ? "available" : "unavailable"}
                    {status.command["handler_error"]
                      ? ` (${field(status.command, "handler_error")})`
                      : ""}{" "}
                    · {field(status.command, "usage")}
                  </p>
                ) : (
                  <p className="text-agent-ink-secondary">
                    command entry unavailable: {status.command_error ?? "no reason given"}
                  </p>
                )}
                {status.limits_error ? (
                  <p className="text-agent-ink-secondary">
                    limits unavailable: {status.limits_error}
                  </p>
                ) : (
                  <p className="text-agent-ink-secondary">
                    limits: max_advisors {field(status.limits, "max_advisors") || "?"} ·
                    max_reference_chars {field(status.limits, "max_reference_chars") || "?"} ·
                    orchestrator workers{" "}
                    {field(status.orchestrator, "max_workers") ||
                      field(status.orchestrator, "error") ||
                      "?"}
                  </p>
                )}
                {"error" in status.redaction ? (
                  <p className="text-agent-ink-secondary">
                    redaction probe unavailable: {field(status.redaction, "error")}
                  </p>
                ) : (
                  <p className="text-agent-ink-secondary">
                    redaction probes: email{" "}
                    {status.redaction["email_masked"] === true ? "masked" : "NOT masked"} · phone{" "}
                    {status.redaction["phone_masked"] === true ? "masked" : "NOT masked"} · secret{" "}
                    {status.redaction["secret_masked"] === true ? "masked" : "NOT masked"}
                  </p>
                )}
              </div>
            )}
          </StateBoundary>
        </div>
      </SettingsCard>

      <SettingsCard title="Run one real MoA round">
        <div className="space-y-2 py-3">
          <Field
            label="Question / prompt"
            hint="The engine redacts PII and secrets before any advisor sees it; the response shows the redacted prompt actually used."
          >
            <textarea
              className={inputCls}
              rows={3}
              value={prompt}
              onChange={(e) => setPrompt(e.target.value)}
            />
          </Field>
          <Field
            label="Candidate models"
            hint="Comma separated model names. The server caps the panel at the engine's max_advisors and re-checks model:use authorization for every one."
          >
            <input
              className={inputCls}
              value={modelsInput}
              onChange={(e) => setModelsInput(e.target.value)}
              placeholder="model-a, model-b"
            />
          </Field>
          <Btn
            disabled={busy || !prompt.trim() || candidateModels.length === 0}
            onClick={() => void runRound()}
          >
            <Network className="size-3.5" /> {busy ? "Running round…" : "Run round"}
          </Btn>
          {runError && (
            <ErrorBox message={`MoA round failed: ${runError}`} onRetry={() => setRunError(null)} />
          )}
        </div>
        {run && (
          <div className="space-y-2 py-3 text-xs">
            <div className="flex flex-wrap items-center gap-2">
              <Badge tone={evidenceTone(run.evidence_kind)}>evidence: {run.evidence_kind}</Badge>
              <span className="text-agent-ink-secondary">{run.total_duration_ms} ms total</span>
            </div>
            <p className="text-agent-ink-secondary">{run.evidence_note}</p>
            <p className="text-agent-ink-secondary">
              prompt actually used (redacted): {run.prompt}
            </p>
            <DataTablePage
              caption="Advisor candidates"
              columns={[
                { id: "model", header: "Model", cell: (c) => c.model_name },
                {
                  id: "outcome",
                  header: "Outcome",
                  cell: (c) => (
                    <Badge tone={c.success ? "green" : "red"}>{c.success ? "ok" : "failed"}</Badge>
                  ),
                },
                {
                  id: "duration",
                  header: "Duration",
                  cell: (c) => <span className="tabular-nums">{c.duration_ms} ms</span>,
                },
                {
                  id: "response",
                  header: "Response / error",
                  cell: (c) =>
                    c.success ? (
                      c.response
                    ) : (
                      <span className="text-agent-status-error">{c.error ?? "no error text"}</span>
                    ),
                },
              ]}
              rows={run.candidates}
              rowKey={(c) => c.model_name}
              empty={
                <span className="text-agent-ink-secondary">
                  No advisor candidates were returned for this round.
                </span>
              }
            />
            <div className="rounded-lg border border-agent-line-subtle p-2">
              <div className="font-semibold text-agent-ink-primary">Consensus</div>
              <pre className="whitespace-pre-wrap break-words">
                {run.consensus_response || "(no consensus text)"}
              </pre>
            </div>
          </div>
        )}
      </SettingsCard>
    </div>
  );
}
