/**
 * The keyless free-router client: the router's own view, the daily sync, and
 * the routed chat. Every answer here is the backend's measured state — the
 * router's cooldowns and health marks are durable, so a sync or a chat attempt
 * changes what the next call sees.
 */

import { get, send } from "./http";

export interface FreeRouterProvider {
  name: string;
  healthy: boolean | null;
  eligible: boolean;
  discovery_ok: boolean | null;
  last_checked: string | null;
  last_success: number | null;
  last_error: string | null;
  consecutive_failures: number | null;
  cooldown_until: number | null;
  latency_ms: number | null;
  model_count: number | null;
  models: string[];
}

export interface FreeRouterView {
  provider_order: string[];
  router_providers: FreeRouterProvider[];
  eligible_candidates: Array<{ provider: string; model: string }>;
  unavailable_reason: string | null;
  retry_after_ms: number | null;
  last_sync_at: number | null;
  due_for_sync: boolean;
  cooldown: { base_seconds: number; max_seconds: number; jitter: number };
}

/** `GET /models/free/router` — health, cooldowns and ranked candidates. */
export async function fetchFreeRouter(): Promise<FreeRouterView> {
  return get<FreeRouterView>(`/models/free/router`, 120000);
}

export interface FreeSyncResult {
  ok: boolean;
  discovered: number;
  providers: number;
  errors: string[];
  last_sync_at: number;
}

/** `POST /models/free/sync` — forced discovery + inconclusive probe marks. */
export async function syncFreeCatalog(): Promise<FreeSyncResult> {
  return send<FreeSyncResult>(`/models/free/sync`, "POST", {}, 180000);
}

export interface FreeChatMessage {
  role: "system" | "user" | "assistant";
  content: string;
}

export interface FreeChatResult {
  text: string;
  provider: string;
  model: string;
  latency_ms: number;
  attempts: Array<{ provider: string; model: string; error: string }>;
}

/** `POST /models/free/chat` — routed chat with honest per-attempt marks. */
export async function freeChat(
  messages: FreeChatMessage[],
  opts?: { model?: string; provider?: string; max_tokens?: number },
): Promise<FreeChatResult> {
  return send<FreeChatResult>(
    `/models/free/chat`,
    "POST",
    {
      model: opts?.model ?? "auto",
      provider: opts?.provider ?? null,
      messages,
      max_tokens: opts?.max_tokens ?? null,
    },
    120000,
  );
}
