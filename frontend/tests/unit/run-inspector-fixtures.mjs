/** A journalled read_file error whose stored status misleadingly says success. */
export function conflictedReadFileEvents({
  includeAlphaToolMeta = false,
  includeArtifact = false,
  includeToolCallType = false,
} = {}) {
  return [
    {
      seq: 5,
      event_type: "llm.ai.response",
      category: "message",
      content: {
        content: "",
        type: "ai",
        id: "ai-2",
        tool_calls: [
          {
            name: "read_file",
            args: { path: "/mnt/user-data/outputs/missing.txt" },
            id: "call-read",
            ...(includeToolCallType ? { type: "tool_call" } : {}),
          },
        ],
      },
      metadata: { caller: "lead_agent" },
      created_at: "2026-09-28T15:10:05.000000+00:00",
    },
    {
      seq: 6,
      event_type: "llm.tool.result",
      category: "message",
      content: {
        content: "Error: File not found: /mnt/user-data/outputs/missing.txt",
        type: "tool",
        name: "read_file",
        tool_call_id: "call-read",
        status: "success",
        ...(includeArtifact ? { artifact: null } : {}),
        ...(includeAlphaToolMeta ? { additional_kwargs: { alpha_tool_meta: {} } } : {}),
      },
      metadata: {},
      created_at: "2026-09-28T15:10:17.164037+00:00",
    },
  ];
}
