import { send } from "./http";

export async function rateMessage(
  threadId: string,
  runId: string,
  rating: 1 | -1,
  category?: string,
): Promise<void> {
  const body: Record<string, unknown> = { rating };
  if (category) body["category"] = category;
  try {
    await send(
      `/threads/${encodeURIComponent(threadId)}/runs/${encodeURIComponent(runId)}/feedback`,
      "PUT",
      body,
    );
  } catch {
    await send(
      `/threads/${encodeURIComponent(threadId)}/runs/${encodeURIComponent(runId)}/feedback`,
      "POST",
      body,
    );
  }
}
