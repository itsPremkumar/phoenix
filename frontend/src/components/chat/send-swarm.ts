/**
 * Swarm dispatch: the one branch that spends a prompt as a multi-agent swarm
 * instead of a single run.
 *
 * Responsibility: decide whether this send is a swarm, dispatch it, and own
 * its own cleanup - it returns before the single-run `try/finally` exists, so
 * nothing else would clear the run lock or the in-flight flag.
 */
import type { Dispatch, SetStateAction } from "react";
import type { ChatRequestFailure } from "@/lib/chat-request-error";
import type { StreamReconnectStatus } from "@/lib/chat-stream";
import { pick, send } from "@/lib/http";
import { buildSwarmSendRequest, SWARM_RUN_ASYNC_BODY } from "@/lib/swarm-send";
import type { LionPetState } from "@/components/lion-pet";

export interface SwarmDispatchInput {
  swarmModeEnabled: boolean;
  /** The trimmed prompt text. */
  content: string;
  swarmMode: string;
  swarmConcurrency: number;
  assistantId: string;
  modelName: string;
  showRequestFailure: (failure: ChatRequestFailure) => Promise<void>;
  setPinnedSwarmId: Dispatch<SetStateAction<string | null>>;
  updateLion: (
    nextState: LionPetState,
    nextMessage?: string,
    resetAfterMs?: number,
  ) => void;
  setIsLoading: Dispatch<SetStateAction<boolean>>;
  setStreamReconnect: (next: StreamReconnectStatus | null) => void;
  abortRef: { current: AbortController | null };
  /** The synchronous run lock of the send in flight. */
  runLock: { current: boolean };
}

/**
 * Resolves `null` when this send is not a swarm; otherwise whether the swarm
 * was dispatched, after clearing the run lock and the in-flight flag.
 */
export async function dispatchSwarm({
  swarmModeEnabled,
  content,
  swarmMode,
  swarmConcurrency,
  assistantId,
  modelName,
  showRequestFailure,
  setPinnedSwarmId,
  updateLion,
  setIsLoading,
  setStreamReconnect,
  abortRef,
  runLock,
}: SwarmDispatchInput): Promise<boolean | null> {
  // The swarm branch. `buildSwarmSendRequest` returns exactly one of the two
  // shapes, so this branch and the `/runs/stream` admission below are mutually
  // exclusive: the prompt is spent once, never as both a run and a swarm.
  const sendRequest = buildSwarmSendRequest({
    swarmModeEnabled,
    content,
    swarmMode,
    swarmConcurrency,
    assistantId,
    modelName,
  });
  if (sendRequest.kind !== "swarm") return null;
  try {
    const created = await send<Record<string, unknown>>("/swarms", "POST", sendRequest.create);
    const swarmId = String(pick(created, ["id", "swarm_id"], "") || "");
    if (!swarmId) {
      await showRequestFailure({ kind: "network" });
      setIsLoading(false);
      setStreamReconnect(null);
      abortRef.current = null;
      runLock.current = false;
      return false;
    }
    await send(sendRequest.runAsyncPath(swarmId), "POST", SWARM_RUN_ASYNC_BODY);
    setPinnedSwarmId(swarmId);
    updateLion("working", "Swarm dispatched. Coordinating quietly.");
    setIsLoading(false);
    setStreamReconnect(null);
    abortRef.current = null;
    runLock.current = false;
    return true;
  } catch {
    await showRequestFailure({ kind: "network" });
    setIsLoading(false);
    setStreamReconnect(null);
    abortRef.current = null;
    runLock.current = false;
    return false;
  }
}
