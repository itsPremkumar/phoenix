/**
 * Swarm operations client: the supervisor tick, consensus, and restart
 * recovery. One function per backend route, and every result is the backend's
 * own verdict — nothing here rounds a partial outcome up to a success.
 */

import { get, send } from "./http";

// ── Supervisor tick ─────────────────────────────────────────────────────────

export interface SwarmStepResult {
  swarm_id: string;
  status: string;
  dispatched: string[];
  ready_tasks?: string[];
  lease_recovered?: number;
  stragglers?: Array<{ task_id: string; title: string; elapsed_seconds: number }>;
  replanned?: string[];
  replans_used?: number;
  max_replans?: number;
  blocked?: string[];
  live_tasks?: number;
  consensus_status?: string | null;
  reason?: string;
}

/** `POST /swarms/{id}/step` — one supervisor tick. */
export async function stepSwarm(swarmId: string): Promise<SwarmStepResult> {
  return send<SwarmStepResult>(
    `/swarms/${encodeURIComponent(swarmId)}/step`,
    "POST",
    {},
    120000,
  );
}

/** `POST /swarms/supervise` — one bounded sweep over every running swarm. */
export async function superviseSwarms(): Promise<{
  swept: number;
  results: SwarmStepResult[];
}> {
  return send(`/swarms/supervise`, "POST", {}, 180000);
}

// ── Consensus ───────────────────────────────────────────────────────────────

export interface ConsensusVoteInput {
  voter: string;
  stance: string;
  weight?: number;
  evidence?: string;
}

export interface ConsensusPolicyInput {
  min_voters?: number;
  quorum?: number;
  threshold?: number;
  require_evidence?: boolean;
}

export interface SwarmConsensusResult {
  status: string;
  approved: boolean;
  total_voters: number;
  counted_voters: number;
  approve_weight: number;
  reject_weight: number;
  agreement: number | null;
  quorum_met: boolean;
  threshold_met: boolean;
  reason: string;
  swarm_id?: string;
  gates_dispatch?: boolean;
}

/** `POST /swarms/{id}/consensus` — evaluate explicit votes for one swarm. */
export async function evaluateSwarmConsensus(
  swarmId: string,
  votes: ConsensusVoteInput[],
  policy?: ConsensusPolicyInput,
): Promise<SwarmConsensusResult> {
  return send<SwarmConsensusResult>(
    `/swarms/${encodeURIComponent(swarmId)}/consensus`,
    "POST",
    { votes, policy: policy ?? null },
  );
}

// ── Restart recovery ────────────────────────────────────────────────────────

export interface RestartStallEvidence {
  running_tasks: Array<{ task_id: string; title: string; attempts: number }>;
  live_looking_claims: number;
  stalled_seconds: number | null;
}

export interface RestartStalledSwarm {
  swarm_id: string;
  goal_id: string;
  objective: string | null;
  state: string;
  evidence: RestartStallEvidence;
}

export interface RestartRecoveryScan {
  stalled: RestartStalledSwarm[];
  count: number;
  fenced_launch_receipts: number;
  scan_truncated: boolean;
  stall_horizon_seconds: number;
}

/** `GET /swarms/restart-recovery` — the bounded scan of restart-stalled swarms. */
export async function fetchRestartRecovery(): Promise<RestartRecoveryScan> {
  return get<RestartRecoveryScan>(`/swarms/restart-recovery`, 120000);
}

/** `POST /swarms/{id}/restart-recovery/resume` — requeue lease-free and run. */
export async function resumeRestartRecovery(
  swarmId: string,
): Promise<{ swarm_id: string; resumed: boolean; requeued_claims: number; reason: string }> {
  return send(
    `/swarms/${encodeURIComponent(swarmId)}/restart-recovery/resume`,
    "POST",
    {},
    120000,
  );
}

/** `POST /swarms/{id}/restart-recovery/abandon` — cancel with a named reason. */
export async function abandonRestartRecovery(
  swarmId: string,
  reason?: string,
): Promise<{ swarm_id: string; abandoned: boolean; reason: string }> {
  return send(
    `/swarms/${encodeURIComponent(swarmId)}/restart-recovery/abandon`,
    "POST",
    { reason: reason ?? null },
  );
}

// ── Recovery inventory (partial creates) ────────────────────────────────────

export interface SwarmRecoveryOrphan {
  goal_id: string;
  objective: string | null;
  task_count: number;
}

/** `GET /swarms/recovery` — planning goals with a task graph and no swarm. */
export async function fetchRecoveryOrphans(): Promise<SwarmRecoveryOrphan[]> {
  const d = await get<Record<string, unknown>>(`/swarms/recovery`);
  const list = (d as { orphans?: unknown }).orphans;
  return Array.isArray(list) ? (list as SwarmRecoveryOrphan[]) : [];
}

/** `POST /swarms/recovery/{goal_id}` — register or discard one partial create. */
export async function recoverSwarmGoal(
  goalId: string,
  action: "register" | "discard",
): Promise<Record<string, unknown>> {
  return send(`/swarms/recovery/${encodeURIComponent(goalId)}`, "POST", { action });
}
