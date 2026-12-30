export interface RunUsageFields {
  total_input_tokens: number | null;
  total_output_tokens: number | null;
  total_tokens: number | null;
  llm_call_count: number | null;
  lead_agent_tokens: number | null;
  subagent_tokens: number | null;
  middleware_tokens: number | null;
  message_count: number | null;
}

function count(value: unknown): number | null {
  return typeof value === "number" && Number.isFinite(value) ? value : null;
}

/**
 * Project the common run-level usage fields from either Gateway run shape.
 * The Rust list route uses `tokens_in` and `tokens_out`, while the detail route
 * uses the expanded names. A total is derived only when both halves were sent.
 */
export function runUsageFields(record: Readonly<Record<string, unknown>>): RunUsageFields {
  const totalInput = count(record["total_input_tokens"]) ?? count(record["tokens_in"]);
  const totalOutput = count(record["total_output_tokens"]) ?? count(record["tokens_out"]);
  return {
    total_input_tokens: totalInput,
    total_output_tokens: totalOutput,
    total_tokens:
      count(record["total_tokens"]) ??
      (totalInput !== null && totalOutput !== null ? totalInput + totalOutput : null),
    llm_call_count: count(record["llm_call_count"]),
    lead_agent_tokens: count(record["lead_agent_tokens"]),
    subagent_tokens: count(record["subagent_tokens"]),
    middleware_tokens: count(record["middleware_tokens"]),
    message_count: count(record["message_count"]),
  };
}
