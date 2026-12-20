/**
 * The run-stream admission body: what the Gateway reads to start one turn.
 *
 * Responsibility: shape the request only. It decides nothing about admission,
 * transport or how the answer is folded, so it stays a pure function of the
 * composer's selection and the optional replay.
 */
import { DEFAULT_EFFORT, type EffortChoice } from "@/lib/reasoning-effort";
import type { SendReplayOptions } from "@/components/chat/send-message-types";

export interface RunStreamBodyInput {
  /** The trimmed prompt text. */
  content: string;
  /** The server-prepared replay, when this turn replaces an existing one. */
  replay: SendReplayOptions | undefined;
  /** The assistant the run executes as. */
  assistantId: string;
  selectedModel: string;
  planMode: boolean;
  reasoningEffort: EffortChoice;
  delegationMode: string;
  subagentConcurrency: number;
  subagentTotal: number;
}

/** The JSON body of `POST /threads/{id}/runs/stream`. */
export function buildRunStreamBody({
  content,
  replay,
  assistantId,
  selectedModel,
  planMode,
  reasoningEffort,
  delegationMode,
  subagentConcurrency,
  subagentTotal,
}: RunStreamBodyInput): Record<string, unknown> {
  return {
    assistant_id: assistantId,
    // A transient browser/network drop must not cancel durable work;
    // the explicit Stop action remains the cancellation boundary.
    on_disconnect: "continue",
    // `custom` carries the root-namespace `task_*` subagent events. Without
    // it the transcript can show only a spinner while a delegation runs.
    stream_mode: ["messages-tuple", "values", "custom"],
    ...(replay
      ? {
          // The prepared payload is authoritative: `input` is the graph
          // input recorded at the base checkpoint (a regenerate re-sends
          // the original question without a second user row; an edit
          // carries the replacement already spliced in), `checkpoint` is
          // the fork point *before* the superseded turn, and `metadata`
          // marks the run as a replay so the paged history hides the
          // attempt it replaces.
          input: replay.prepared.input,
          checkpoint: replay.prepared.checkpoint,
          metadata: replay.prepared.metadata,
        }
      : { input: { messages: [{ role: "user", content }] } }),
    config: {
      configurable: {
        model_name: selectedModel,
        ...(planMode ? { is_plan_mode: true } : {}),
        // `default` is omitted rather than sent as a level: it means "no
        // explicit request", and sending the literal string would be
        // rejected by the run boundary.
        ...(reasoningEffort !== DEFAULT_EFFORT
          ? { reasoning_effort: reasoningEffort }
          : {}),
        ...(delegationMode.startsWith("type:")
          ? { preferred_subagent_type: delegationMode.slice("type:".length) }
          : {}),
        ...(delegationMode.startsWith("category:")
          ? { preferred_subagent_category: delegationMode.slice("category:".length) }
          : {}),
        ...(delegationMode !== "off"
          ? {
              max_concurrent_subagents: subagentConcurrency,
              max_total_subagents: subagentTotal,
            }
          : {}),
      },
    },
    // The delegation opt-in. `RunCreateRequest.autonomous` is the
    // server-owned switch: `start_run` applies `subagent_enabled` only
    // after ordinary client context has been sanitized, so this cannot
    // widen authorization, tool allowlists, sandbox policy, budgets or
    // ownership - it changes whether the `task` tool exists.
    //
    // Sent only when on. `false` is the default posture, and writing the
    // literal would be indistinguishable from a caller asserting it.
    ...(delegationMode !== "off" ? { autonomous: true } : {}),
  };
}
