/**
 * Bot subagent-preset assignment through the Rust workforce API.
 *
 * The preset list is server-owned: it contains only contributions currently available from the
 * plugin host. Assignment is persisted as `metadata.subagent_preset` by the bot repository, so
 * this client never maintains a second catalog or profile store.
 */

import { get, send } from "./http";

export interface SubagentPresetOption {
  id: string;
  name: string;
  description: string;
  role: string;
  max_steps: number;
}

export interface BotSubagentPresetSelection {
  bot_id: string;
  preset_id: string | null;
}

function record(value: unknown): Record<string, unknown> | null {
  return value !== null && typeof value === "object" && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : null;
}

function presetFrom(value: unknown): SubagentPresetOption {
  const row = record(value);
  if (
    !row
    || typeof row.id !== "string" || !row.id.trim()
    || typeof row.name !== "string"
    || typeof row.description !== "string"
    || typeof row.role !== "string"
    || typeof row.max_steps !== "number"
    || !Number.isSafeInteger(row.max_steps)
    || row.max_steps < 1
  ) {
    throw new Error("The API returned a malformed subagent preset contribution.");
  }
  return {
    id: row.id,
    name: row.name,
    description: row.description,
    role: row.role,
    max_steps: row.max_steps,
  };
}

function selectionFrom(value: unknown): BotSubagentPresetSelection {
  const row = record(value);
  if (!row || typeof row.bot_id !== "string") {
    throw new Error("The API returned an invalid bot preset selection.");
  }
  if (row.preset_id !== null && typeof row.preset_id !== "string") {
    throw new Error("The API returned an invalid preset identifier.");
  }
  return { bot_id: row.bot_id, preset_id: row.preset_id };
}

export async function fetchSubagentPresets(): Promise<SubagentPresetOption[]> {
  const payload = record(await get<unknown>("/presets"));
  if (!payload || !Array.isArray(payload.data)) {
    throw new Error("The API returned an invalid subagent preset catalog.");
  }
  return payload.data.map(presetFrom);
}

export async function fetchBotSubagentPreset(botId: string): Promise<BotSubagentPresetSelection> {
  return selectionFrom(await get<unknown>(`/bots/${encodeURIComponent(botId)}/subagent-preset`));
}

export async function saveBotSubagentPreset(
  botId: string,
  presetId: string | null,
): Promise<BotSubagentPresetSelection> {
  const saved = selectionFrom(
    await send<unknown>(`/bots/${encodeURIComponent(botId)}/subagent-preset`, "PUT", {
      preset_id: presetId,
    }),
  );
  if (saved.bot_id !== botId) {
    throw new Error("The API saved a preset selection for a different bot.");
  }
  return saved;
}
