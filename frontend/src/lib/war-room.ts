/**
 * War Room API client: the network layer.
 *
 * The types and the honesty rules live in ./war-room-model, which imports
 * nothing, so their tests run without a bundler. This file adds the reads and
 * the lifecycle writes a person performs deliberately.
 *
 * The model-facing `war_room` tool can also open a room, because deliberation
 * spends tokens. These calls exist so a human can open one explicitly, watch
 * what happened, add evidence, judge it, and close it afterwards.
 *
 * A failed read throws. It is never turned into an empty list, because "no runs
 * exist" and "the read failed" are different facts and a dashboard must not
 * conflate them.
 */

import { get, send } from "@/lib/http";
import {
  lifecycleFromState,
  type Analytics,
  type ContributionDraft,
  type MemberReceipt,
  type QuorumDecision,
  type RunListItem,
  type RunStatus,
  type StageResult,
  type Transcript,
  type TriggerDecision,
  type TriggerPolicy,
  type WarRoomPolicy,
  type WarRoomRun,
} from "./war-room-model";

export * from "./war-room-model";

interface BackendWarRoomRecord {
  id: string;
  question?: string;
  policy?: string;
  state?: string;
  rounds?: number;
  created_at?: string;
  closed_at?: string | null;
}

interface BackendWarContribution {
  id?: string;
  room_id?: string;
  round?: number;
  author?: string;
  stance?: string;
  body?: string;
  created_at?: string;
}

interface BackendWarTally {
  supports?: number;
  opposes?: number;
  unsure?: number;
}

function mapRoomState(state: string | undefined): RunStatus | "unreadable" {
  switch (state) {
    case "open":
    case "running":
      return "running";
    case "agreed":
    case "closed":
    case "succeeded":
      return "succeeded";
    case "pending":
    case "partial":
    case "failed":
    case "timeout":
    case "cancelled":
      return state;
    default:
      return "unreadable";
  }
}

function mapRecordToListItem(record: BackendWarRoomRecord, room = "war-room"): RunListItem {
  return {
    run_id: record.id,
    room,
    status: mapRoomState(record.state),
    strategy: record.policy,
    topic: record.question,
    started_at: record.created_at ?? undefined,
    finished_at: record.closed_at ?? undefined,
  };
}

function mapRecordToRun(
  record: BackendWarRoomRecord,
  contributions: BackendWarContribution[],
  tally: BackendWarTally | undefined,
  roomScope = "war-room",
): WarRoomRun {
  const agreeing: string[] = [];
  const dissenting: string[] = [];
  const isolated: string[] = [];
  const dissentText: Record<string, string> = {};
  const byRound = new Map<number, BackendWarContribution[]>();
  for (const c of contributions) {
    const r = typeof c.round === "number" ? c.round : 1;
    const list = byRound.get(r) ?? [];
    list.push(c);
    byRound.set(r, list);
    const author = c.author ?? "unknown";
    if (c.stance === "supports") {
      if (!agreeing.includes(author)) agreeing.push(author);
    } else if (c.stance === "opposes") {
      if (!dissenting.includes(author)) dissenting.push(author);
      if (c.body) dissentText[author] = c.body;
    } else if (!isolated.includes(author)) {
      isolated.push(author);
    }
  }
  const agree = tally?.supports ?? agreeing.length;
  const disagree = tally?.opposes ?? dissenting.length;
  const amend = tally?.unsure ?? isolated.length;
  const totalVotes = agree + disagree + amend;
  const passed = record.state === "agreed" || record.state === "closed" || record.state === "succeeded";
  const quorum: QuorumDecision | null =
    totalVotes > 0 || tally
      ? {
          stage: "deliberation",
          policy: record.policy ?? "any",
          required_votes: 1,
          eligible_voters: totalVotes,
          agree,
          disagree,
          amend,
          total_votes: totalVotes,
          passed,
          proposal_id: record.id,
          engine_status: record.state ?? "open",
          engine_agrees_with_policy: passed,
          consensus: {
            agreeing,
            dissenting,
            isolated,
            unparsed: [],
            agreed_claims: [],
            dissent_text: dissentText,
            correlated_groups: {},
            correlation_adjusted: false,
            agreement_ratio: totalVotes > 0 ? agree / totalVotes : 0,
          },
          collusion: { flagged: false, similarity: 0, reasons: [], redundant_members: [] },
          taint_findings: [],
          human_line: `${agree} support, ${disagree} oppose, ${amend} unsure (${record.policy ?? "any"})`,
        }
      : null;

  const stages: StageResult[] = Array.from(byRound.entries())
    .sort(([a], [b]) => a - b)
    .map(([roundNum, items]) => {
      const stageName = `round_${roundNum}`;
      // A contribution row is not a receipt: the backend records who said
      // what and when, and nothing about how the turn executed. Every absent
      // field says so rather than borrowing the words a measured receipt uses
      // - "succeeded", "0ms" and "clean" would each be an invented verdict.
      const receipts: MemberReceipt[] = items.map((c, idx) => ({
        stage: stageName,
        participant: c.author ?? "unknown",
        // No execution status exists on the wire.
        status: "not reported",
        output: c.body ?? "",
        error: "",
        error_type: "",
        // `formatDuration` renders a non-finite duration as "-"; a measured
        // zero would claim the contribution took no time.
        duration_ms: Number.NaN,
        seq: idx + 1,
        persistence_error: "",
        // A stance is not a claim stated in words; the stance is already
        // counted in the quorum tally.
        claims: [],
        self_confidence: null,
        // War rooms record no taint screening (the analytics route states
        // this in its own notes), so the receipt is unscreened - never clean.
        taint: "unscreened",
        taint_categories: [],
        // The route reports no serving model per contribution.
        model_id: "",
        // Nothing was screened, so nothing is known to be tainted either.
        tainted: false,
      }));
      return {
        name: stageName,
        status: mapRoomState(record.state),
        budget: {},
        receipts,
        quorum: null,
        synthesis: "",
        error: "",
        started_at: items[0]?.created_at ?? record.created_at ?? "",
        finished_at: items[items.length - 1]?.created_at ?? record.closed_at ?? "",
      };
    });

  return {
    run_id: record.id,
    room: roomScope,
    status: mapRoomState(record.state),
    lifecycle: lifecycleFromState(record.state),
    strategy: record.policy ?? "",
    strategy_rationale: "",
    topic: record.question,
    synthesis: null,
    error: "",
    failure_reason: "",
    started_at: record.created_at ?? "",
    finished_at: record.closed_at ?? "",
    killed_by: "",
    stages,
    minority_dissent: Object.keys(dissentText).length > 0 ? { deliberation: dissentText } : {},
    taint_findings: [],
    tainted: false,
    // A room read from stored records carries no consensus verification and
    // no taint screen; the header badge must not imply either ran.
    verification: "unverified",
    final_quorum: quorum,
    transcript_errors: [],
    receipt_loss: [],
  };
}

export async function fetchWarRooms(opts: { room?: string; limit?: number } = {}): Promise<RunListItem[]> {
  const params = new URLSearchParams();
  if (opts.room) params.set("room", opts.room);
  if (opts.limit) params.set("limit", String(opts.limit));
  const query = params.toString();
  const data = await get<{
    ok?: boolean;
    runs?: RunListItem[];
    data?: BackendWarRoomRecord[];
  }>(`/api/war-rooms${query ? `?${query}` : ""}`);
  if (Array.isArray(data.runs)) return data.runs;
  if (Array.isArray(data.data)) {
    return data.data.map((record) => mapRecordToListItem(record, opts.room ?? "war-room"));
  }
  return [];
}

export async function fetchWarRoom(runId: string, room?: string): Promise<WarRoomRun> {
  const query = room ? `?room=${encodeURIComponent(room)}` : "";
  const data = await get<{
    ok?: boolean;
    run?: WarRoomRun;
    data?: BackendWarRoomRecord;
    contributions?: BackendWarContribution[];
    tally?: BackendWarTally;
  }>(`/api/war-rooms/${encodeURIComponent(runId)}${query}`);
  if (data.run) return data.run;
  if (data.data) {
    return mapRecordToRun(data.data, data.contributions ?? [], data.tally, room ?? "war-room");
  }
  throw new Error(`War room ${runId} returned an empty response.`);
}

export async function fetchWarRoomTranscript(runId: string, room?: string, limit?: number): Promise<Transcript> {
  const params = new URLSearchParams();
  if (room) params.set("room", room);
  if (limit) params.set("limit", String(limit));
  const query = params.toString();
  return get<Transcript>(`/api/war-rooms/${encodeURIComponent(runId)}/transcript${query ? `?${query}` : ""}`);
}

export async function fetchWarRoomAnalytics(room?: string): Promise<Analytics> {
  const query = room ? `?room=${encodeURIComponent(room)}` : "";
  return get<Analytics>(`/api/war-rooms/analytics${query}`);
}

export async function fetchTriggerPolicy(): Promise<TriggerPolicy> {
  const data = await get<{ ok: boolean; policy: TriggerPolicy }>("/api/war-rooms/trigger-policy");
  return data.policy;
}

export async function evaluateWarRoom(topic: string, simulateEnabled = true): Promise<TriggerDecision> {
  const data = await send<{ ok: boolean; decision: TriggerDecision }>("/api/war-rooms/evaluate", "POST", {
    topic,
    simulate_enabled: simulateEnabled,
  });
  return data.decision;
}

// --- lifecycle writes ------------------------------------------------------

/**
 * Open a room explicitly.
 *
 * The created record is mapped through the same shape the reads use, so the
 * view can select it immediately instead of waiting for a list refresh to
 * agree with the POST.
 */
export async function createWarRoom(question: string, policy: WarRoomPolicy = "any"): Promise<WarRoomRun> {
  const data = await send<{ data?: BackendWarRoomRecord }>("/api/war-rooms", "POST", {
    question,
    policy,
  });
  if (!data.data) {
    throw new Error("The war room was created but the server returned no record.");
  }
  return mapRecordToRun(data.data, [], undefined);
}

export interface ContributionReceipt {
  id: string | null;
  round: number | null;
  /** True when this contribution met quorum and the room closed. */
  agreed: boolean;
  roomState: string | null;
}

export async function contributeToWarRoom(
  runId: string,
  draft: ContributionDraft,
): Promise<ContributionReceipt> {
  const data = await send<{
    data?: BackendWarContribution;
    room?: BackendWarRoomRecord | null;
    agreed?: boolean;
  }>(`/api/war-rooms/${encodeURIComponent(runId)}/contributions`, "POST", {
    author: draft.author,
    stance: draft.stance,
    body: draft.body,
  });
  return {
    id: data.data?.id ?? null,
    round: typeof data.data?.round === "number" ? data.data.round : null,
    agreed: data.agreed === true,
    roomState: data.room?.state ?? null,
  };
}

/** Close an open room. The server refuses a contribution after this. */
export async function closeWarRoom(runId: string): Promise<WarRoomRun> {
  const data = await send<{ data?: BackendWarRoomRecord }>(
    `/api/war-rooms/${encodeURIComponent(runId)}/close`,
    "POST",
    {},
  );
  if (!data.data) {
    throw new Error(`War room ${runId} was closed but the server returned no record.`);
  }
  return mapRecordToRun(data.data, [], undefined);
}
