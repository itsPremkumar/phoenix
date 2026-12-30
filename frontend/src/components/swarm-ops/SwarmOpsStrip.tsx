"use client";

/**
 * The supervisor operations strip for one expanded swarm row: the tick, the
 * consensus evaluation, and restart recovery. Every button calls exactly one
 * backend route and renders exactly the verdict that route returned — a
 * `consensus_pending` tick, a rejected consensus, and a refused resume are
 * three different facts and are shown as three different facts.
 */

import { LifeBuoy, Play, Scale } from "lucide-react";
import { useState } from "react";
import { Btn } from "@/components/ui";
import { errMsg } from "@/lib/http";
import {
  abandonRestartRecovery,
  evaluateSwarmConsensus,
  fetchRestartRecovery,
  type RestartRecoveryScan,
  resumeRestartRecovery,
  type SwarmConsensusResult,
  type SwarmStepResult,
  stepSwarm,
} from "@/lib/swarm-ops";

export function SwarmOpsStrip({ swarmId }: { swarmId: string }) {
  const [busy, setBusy] = useState<string | null>(null);
  const [stepResult, setStepResult] = useState<SwarmStepResult | null>(null);
  const [consensus, setConsensus] = useState<SwarmConsensusResult | null>(null);
  const [recovery, setRecovery] = useState<RestartRecoveryScan | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [showConsensus, setShowConsensus] = useState(false);
  const [voter, setVoter] = useState("");
  const [stance, setStance] = useState("approve");
  const [evidence, setEvidence] = useState("");

  const flash = (message: string) => {
    setNotice(message);
    setError(null);
  };

  const onStep = async () => {
    setBusy("step");
    setError(null);
    try {
      const result = await stepSwarm(swarmId);
      setStepResult(result);
      flash(
        result.status === "consensus_pending"
          ? `Held: ${result.reason ?? "consensus not approved"}`
          : `Tick done: ${result.status}, ${result.ready_tasks?.length ?? 0} ready, ${result.replanned?.length ?? 0} replanned`,
      );
    } catch (e) {
      setError(errMsg(e));
    } finally {
      setBusy(null);
    }
  };

  const onConsensus = async () => {
    if (!voter.trim()) {
      setError("a consensus vote needs a voter name");
      return;
    }
    setBusy("consensus");
    setError(null);
    try {
      const result = await evaluateSwarmConsensus(swarmId, [
        {
          voter: voter.trim(),
          stance,
          ...(evidence.trim() ? { evidence: evidence.trim() } : {}),
        },
      ]);
      setConsensus(result);
      flash(`Consensus ${result.status}: ${result.reason}`);
    } catch (e) {
      setError(errMsg(e));
    } finally {
      setBusy(null);
    }
  };

  const onScan = async () => {
    setBusy("scan");
    setError(null);
    try {
      const scan = await fetchRestartRecovery();
      setRecovery(scan);
      const mine = scan.stalled.find((row) => row.swarm_id === swarmId);
      flash(
        mine
          ? "This swarm is restart-stalled: its leases expired and the row is still."
          : `Scan done: ${scan.count} stalled swarm(s), ${scan.fenced_launch_receipts} fenced receipt(s). This swarm is not stalled.`,
      );
    } catch (e) {
      setError(errMsg(e));
    } finally {
      setBusy(null);
    }
  };

  const onResume = async () => {
    setBusy("resume");
    setError(null);
    try {
      const result = await resumeRestartRecovery(swarmId);
      flash(
        `Resumed after restart: ${result.requeued_claims} expired claim(s) requeued lease-free`,
      );
    } catch (e) {
      setError(errMsg(e));
    } finally {
      setBusy(null);
    }
  };

  const onAbandon = async () => {
    setBusy("abandon");
    setError(null);
    try {
      const result = await abandonRestartRecovery(swarmId, "abandoned_after_restart");
      flash(`Abandoned: ${result.reason}`);
    } catch (e) {
      setError(errMsg(e));
    } finally {
      setBusy(null);
    }
  };

  return (
    <div className="rounded-lg border border-border/60 bg-muted/20 p-2 text-[11px]">
      <p className="mb-1.5 flex items-center gap-1 font-medium text-foreground">
        <Play className="size-3" aria-hidden="true" /> Supervisor operations
      </p>
      <div className="flex flex-wrap gap-1.5">
        <Btn
          onClick={() => {
            void onStep();
          }}
          disabled={busy !== null}
          className="text-[11px]"
        >
          <Scale className="mr-1 inline size-3" aria-hidden="true" /> Step
        </Btn>
        <Btn
          onClick={() => setShowConsensus((v) => !v)}
          disabled={busy !== null}
          className="text-[11px]"
        >
          <Scale className="mr-1 inline size-3" aria-hidden="true" /> Consensus
        </Btn>
        <Btn
          onClick={() => {
            void onScan();
          }}
          disabled={busy !== null}
          className="text-[11px]"
        >
          <LifeBuoy className="mr-1 inline size-3" aria-hidden="true" /> Check restart
        </Btn>
        {recovery?.stalled.some((row) => row.swarm_id === swarmId) ? (
          <>
            <Btn
              onClick={() => {
                void onResume();
              }}
              disabled={busy !== null}
              className="text-[11px]"
            >
              Resume after restart
            </Btn>
            <Btn
              onClick={() => {
                void onAbandon();
              }}
              disabled={busy !== null}
              className="text-[11px]"
            >
              Abandon
            </Btn>
          </>
        ) : null}
      </div>
      {showConsensus ? (
        <div className="mt-2 space-y-1.5 rounded-md border border-border/50 p-2">
          <div className="flex flex-wrap gap-1.5">
            <input
              value={voter}
              onChange={(e) => setVoter(e.target.value)}
              placeholder="voter name"
              className="rounded-md border border-border bg-background px-2 py-1 text-[11px] w-32"
            />
            <select
              value={stance}
              onChange={(e) => setStance(e.target.value)}
              className="rounded-md border border-border bg-background px-2 py-1 text-[11px]"
            >
              <option value="approve">approve</option>
              <option value="reject">reject</option>
              <option value="abstain">abstain</option>
            </select>
            <input
              value={evidence}
              onChange={(e) => setEvidence(e.target.value)}
              placeholder="evidence (optional)"
              className="flex-1 rounded-md border border-border bg-background px-2 py-1 text-[11px]"
            />
            <Btn
              onClick={() => {
                void onConsensus();
              }}
              disabled={busy !== null}
              className="text-[11px]"
            >
              Submit vote
            </Btn>
          </div>
          <p className="text-[11px] text-muted-foreground">
            One vote per submission; a voter who repeats themselves is neutralized, not counted
            twice. Approval needs the policy quorum and weighted threshold (defaults 2 voters, 0.5,
            0.75).
          </p>
        </div>
      ) : null}
      {consensus ? (
        <p className="mt-1.5 text-[11px] text-muted-foreground">
          Consensus {consensus.status} — {consensus.reason}
          {consensus.gates_dispatch ? " · dispatch stays gated" : ""}
        </p>
      ) : null}
      {stepResult ? (
        <p className="mt-1.5 text-[11px] text-muted-foreground">
          Last tick: {stepResult.status}
          {stepResult.lease_recovered ? ` · ${stepResult.lease_recovered} lease(s) recovered` : ""}
          {stepResult.blocked?.length ? ` · ${stepResult.blocked.length} blocked` : ""}
          {stepResult.live_tasks !== undefined ? ` · ${stepResult.live_tasks} live` : ""}
        </p>
      ) : null}
      {notice ? <p className="mt-1 text-[11px] text-emerald-600">{notice}</p> : null}
      {error ? <p className="mt-1 text-[11px] text-red-600">{error}</p> : null}
    </div>
  );
}
