/**
 * SurrealDB-backed operator preferences, read cursors, souls, prompt history,
 * and unified skill document clients.
 */

import { get, send } from "./http";

export interface PreferenceRecord<T = Record<string, unknown>> {
  owner_id: string;
  namespace: string;
  payload: T;
}

export interface ReadCursorRecord {
  owner_id: string;
  channel: string;
  scope_id: string;
  seen_at: string;
}

export interface SoulDocRecord {
  owner_id: string;
  kind: "soul" | "user";
  scope_id: string;
  body_md: string;
  version: number;
}

export interface PromptHistoryRecord {
  owner_id: string;
  session_id?: string | null;
  text: string;
}

export interface SkillDocRecord {
  owner_id: string;
  slug: string;
  name: string;
  description: string;
  body_md: string;
  tier: string;
  active_version: number;
  source_hash: string;
}

export async function getServerPreference<T = Record<string, unknown>>(
  namespace: string,
): Promise<T | null> {
  try {
    const res = await get<{ ok: boolean; data?: PreferenceRecord<T> }>(
      `/preferences/${encodeURIComponent(namespace)}`,
    );
    return res.data?.payload ?? null;
  } catch {
    return null;
  }
}

export async function saveServerPreference<T = Record<string, unknown>>(
  namespace: string,
  payload: T,
): Promise<void> {
  await send(`/preferences/${encodeURIComponent(namespace)}`, "PUT", { payload });
}

export async function deleteServerPreference(namespace: string): Promise<void> {
  await send(`/preferences/${encodeURIComponent(namespace)}`, "DELETE");
}



export async function listReadCursors(channel: string): Promise<ReadCursorRecord[]> {
  const res = await get<{ ok: boolean; data?: ReadCursorRecord[] }>(
    `/cursors/${encodeURIComponent(channel)}`,
  );
  return res.data ?? [];
}

export async function saveReadCursor(
  channel: string,
  scopeId: string,
  seenAt: string,
): Promise<void> {
  await send(
    `/cursors/${encodeURIComponent(channel)}/${encodeURIComponent(scopeId)}`,
    "PUT",
    { seen_at: seenAt },
  );
}

export async function getSoulDoc(
  kind: "soul" | "user",
  scopeId = "default",
): Promise<SoulDocRecord | null> {
  try {
    const res = await get<{ ok: boolean; data?: SoulDocRecord }>(
      `/souls/${encodeURIComponent(kind)}/${encodeURIComponent(scopeId)}`,
    );
    return res.data ?? null;
  } catch {
    return null;
  }
}

export async function saveSoulDoc(
  kind: "soul" | "user",
  scopeId: string,
  bodyMd: string,
): Promise<SoulDocRecord> {
  const res = await send<{ ok: boolean; data: SoulDocRecord }>(
    `/souls/${encodeURIComponent(kind)}/${encodeURIComponent(scopeId)}`,
    "PUT",
    { body_md: bodyMd },
  );
  return res.data;
}

export async function searchPromptHistory(q = "", limit = 50): Promise<PromptHistoryRecord[]> {
  const params = new URLSearchParams();
  if (q.trim()) params.set("q", q.trim());
  params.set("limit", String(limit));
  const res = await get<{ ok: boolean; data?: PromptHistoryRecord[] }>(
    `/prompt-history?${params.toString()}`,
  );
  return res.data ?? [];
}

export async function appendPromptHistory(
  text: string,
  sessionId?: string,
): Promise<void> {
  await send("/prompt-history", "POST", { text, session_id: sessionId });
}

export async function searchSkillDocs(q: string, limit = 20): Promise<SkillDocRecord[]> {
  const res = await get<{ ok: boolean; data?: SkillDocRecord[] }>(
    `/skills/search?q=${encodeURIComponent(q)}&limit=${limit}`,
  );
  return res.data ?? [];
}
