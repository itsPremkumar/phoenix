/**
 * A failed run's honest classification: which failure kind the card shows, the
 * support identity the Gateway attached, and the reason it reported - or the
 * durable run record's reason when the stream carried none.
 *
 * Responsibility: map an error to the card's data. It never paints anything
 * and never decides control flow, so the send path stays in charge of what a
 * failure means for the run.
 */
import { ApiClientError } from "@/lib/api-client";
import type { ChatRequestFailure } from "@/lib/chat-request-error";
import { chatSupportId } from "@/lib/chat-support-id";
import { StreamRunFailure } from "@/lib/chat-stream";

export interface RunFailureInput {
  error: unknown;
  /** The run's abort signal; Stop turns any failure into the stopped card. */
  signal: AbortSignal;
  /** Whether the admission POST succeeded before the failure. */
  responseStarted: boolean;
  /** The run id the stream attached, when it got that far. */
  streamedRunId: string | undefined;
  threadId: string;
  /** Best-effort read of a failed run's own reason from the durable record. */
  readRunFailure: (threadId: string, runId: string) => Promise<string | null>;
}

export async function describeRunFailure({
  error,
  signal,
  responseStarted,
  streamedRunId,
  threadId,
  readRunFailure,
}: RunFailureInput): Promise<ChatRequestFailure> {
  // The run's own failure identity (stable code + correlation id) is the
  // only evidence an operator can act on, and the Gateway has always sent
  // it. `StreamRunFailure` is the one place it survives the stream layer;
  // a bare ApiClientError carries no run context, so `supportId` stays
  // undefined and the sentence renders exactly as it did before.
  const supportId =
    error instanceof StreamRunFailure
      ? chatSupportId(error.sseError)
      : null;
  // The SSE error frame carries the Gateway's reason when it sent one;
  // otherwise the durable run record is the only account of why it
  // failed. Both are untrusted text and are sanitized when rendered.
  const sseReason =
    error instanceof StreamRunFailure ? error.sseError?.message ?? null : null;
  const serverReason =
    sseReason ??
    (!signal.aborted && streamedRunId
      ? await readRunFailure(threadId, streamedRunId)
      : null);
  return signal.aborted
    ? { kind: "stopped", supportId }
    : !responseStarted &&
        error instanceof ApiClientError &&
        error.kind === "http"
      ? { kind: "http", status: error.status, detail: error.detail, supportId }
      : {
          kind: responseStarted ? "stream" : "network",
          supportId,
          detail: serverReason,
        };
}
