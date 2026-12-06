/**
 * Per-bot settings client.
 *
 * Routes (all under `/api`, so paths here are Gateway-relative):
 *
 *   GET /bots/{name}/settings            -> { sections: { <section>: <value> } }
 *   GET /bots/{name}/settings/{section}  -> { section, value, version, updated_at }
 *   PUT /bots/{name}/settings/{section}  -> same shape, body { value, expected_version? }
 *
 * Honesty rules this client exists to enforce:
 *
 *  - **Only what the server sent.** Every field on every section type is
 *    optional, and a parser leaves a key *absent* when the server did not send
 *    it (or sent an unreadable type). Nothing here invents a default: a form
 *    renders "not reported" for absent, it never shows `false`/`0`/`""` as if
 *    the server had answered them.
 *  - **`reportedSections` is the server's list.** The GET-all response may
 *    carry only some sections; the parser reports exactly the keys it saw, so
 *    "reported empty" stays distinguishable from "not reported at all".
 *  - **Tolerant by construction.** A malformed payload (wrong type, null,
 *    array) parses to an empty section rather than throwing on mount: a panel
 *    that throws is a panel the operator can never open to fix the value.
 *  - Sections without a dedicated form yet keep the server's object verbatim;
 *    this client does not pretend to know their field schema.
 */

import { get, send } from "./http";
import { objectOr, optBool, optNum, optStr } from "./api-envelope";

/** Every section the Gateway contract names, in contract order. */
export const BOT_SETTING_SECTIONS = [
  "general",
  "instructions",
  "chat",
  "memory",
  "voice",
  "tools",
  "plugins",
  "providers",
  "safety",
] as const;

export type BotSettingSection = (typeof BOT_SETTING_SECTIONS)[number];

// ── Section shapes (all fields optional: only what the server sent) ────────

export interface GeneralSettings {
  display_name?: string;
  role?: string;
  department?: string;
  reports_to?: string;
  heartbeat?: string;
  succession_fallback?: string;
  avatar?: string;
}

export interface InstructionsSettings {
  soul?: string;
  instructions?: string;
  personality?: string;
}

export interface ChatSettings {
  reasoning_effort?: string;
  streaming?: boolean;
  tool_call_display?: string;
  temperature?: number;
}

export interface MemorySettings {
  enabled?: boolean;
  provider?: string;
  context_files?: string[];
}

export interface VoiceSettings {
  enabled?: boolean;
  tts_provider?: string;
  wake_word?: string;
}

/**
 * Sections the shell does not render a form for yet. Their value is kept
 * verbatim so a future form can read exactly what the Gateway sent without
 * this client having guessed a schema in the meantime.
 */
export interface ToolsSettings {
  [key: string]: unknown;
}
export interface PluginsSettings {
  [key: string]: unknown;
}
export interface ProvidersSettings {
  [key: string]: unknown;
}
export interface SafetySettings {
  [key: string]: unknown;
}

/** Section name -> the value shape the Gateway stores for it. */
export interface SectionValueMap {
  general: GeneralSettings;
  instructions: InstructionsSettings;
  chat: ChatSettings;
  memory: MemorySettings;
  voice: VoiceSettings;
  tools: ToolsSettings;
  plugins: PluginsSettings;
  providers: ProvidersSettings;
  safety: SafetySettings;
}

export type BotSettingsSections = Partial<SectionValueMap>;

export interface BotSettings {
  sections: BotSettingsSections;
  /** Section keys the GET-all response actually carried, in contract order. */
  reportedSections: BotSettingSection[];
}

/** One section's envelope: what was stored, at which version, when. */
export interface BotSettingEntry<S extends BotSettingSection = BotSettingSection> {
  section: S;
  value: SectionValueMap[S];
  /** Optimistic-concurrency token; `null` when the Gateway did not report one. */
  version: number | null;
  updated_at: string | null;
}

// ── Parsers ───────────────────────────────────────────────────────────────

type FieldParsers<T> = { [K in keyof T]?: (raw: unknown) => T[K] | null };

/**
 * Parse one section record field by field.
 *
 * A field is written only when its parser returns a value; `null` means
 * "absent or unreadable" and leaves the key out entirely. `false` and `0` are
 * values and are kept.
 */
function parseSection<T extends object>(value: unknown, fields: FieldParsers<T>): T {
  const raw = objectOr(value);
  const out = {} as T;
  for (const key of Object.keys(fields) as Array<keyof T>) {
    const parse = fields[key];
    if (!parse) continue;
    const parsed = parse(raw[String(key)]);
    if (parsed !== null && parsed !== undefined) out[key] = parsed;
  }
  return out;
}

/** Strings only; an empty array is the server's answer and is preserved. */
function strList(raw: unknown): string[] | null {
  if (!Array.isArray(raw)) return null;
  return raw.filter((item): item is string => typeof item === "string");
}

export function parseGeneralSettings(value: unknown): GeneralSettings {
  return parseSection<GeneralSettings>(value, {
    display_name: optStr,
    role: optStr,
    department: optStr,
    reports_to: optStr,
    heartbeat: optStr,
    succession_fallback: optStr,
    avatar: optStr,
  });
}

export function parseInstructionsSettings(value: unknown): InstructionsSettings {
  return parseSection<InstructionsSettings>(value, {
    soul: optStr,
    instructions: optStr,
    personality: optStr,
  });
}

export function parseChatSettings(value: unknown): ChatSettings {
  return parseSection<ChatSettings>(value, {
    reasoning_effort: optStr,
    streaming: optBool,
    tool_call_display: optStr,
    temperature: optNum,
  });
}

export function parseMemorySettings(value: unknown): MemorySettings {
  return parseSection<MemorySettings>(value, {
    enabled: optBool,
    provider: optStr,
    context_files: strList,
  });
}

export function parseVoiceSettings(value: unknown): VoiceSettings {
  return parseSection<VoiceSettings>(value, {
    enabled: optBool,
    tts_provider: optStr,
    wake_word: optStr,
  });
}

export function parseToolsSettings(value: unknown): ToolsSettings {
  return objectOr(value);
}

export function parsePluginsSettings(value: unknown): PluginsSettings {
  return objectOr(value);
}

export function parseProvidersSettings(value: unknown): ProvidersSettings {
  return objectOr(value);
}

export function parseSafetySettings(value: unknown): SafetySettings {
  return objectOr(value);
}

const SECTION_PARSERS: { [S in BotSettingSection]: (value: unknown) => SectionValueMap[S] } = {
  general: parseGeneralSettings,
  instructions: parseInstructionsSettings,
  chat: parseChatSettings,
  memory: parseMemorySettings,
  voice: parseVoiceSettings,
  tools: parseToolsSettings,
  plugins: parsePluginsSettings,
  providers: parseProvidersSettings,
  safety: parseSafetySettings,
};

/** Parse one section's value with the parser that owns it (exported for tests). */
export function parseSectionValue<S extends BotSettingSection>(section: S, value: unknown): SectionValueMap[S] {
  return SECTION_PARSERS[section](value);
}

/**
 * Parse the GET-all envelope. Keys the server sent are reported even when
 * their value is unreadable; keys it did not send are absent from both maps.
 */
export function parseBotSettings(body: unknown): BotSettings {
  const raw = objectOr(objectOr(body).sections);
  const sections: BotSettingsSections = {};
  const reportedSections: BotSettingSection[] = [];
  for (const section of BOT_SETTING_SECTIONS) {
    if (!(section in raw)) continue;
    reportedSections.push(section);
    (sections as Record<BotSettingSection, unknown>)[section] = parseSectionValue(section, raw[section]);
  }
  return { sections, reportedSections };
}

/** Parse the single-section envelope, using the requested section as the parser. */
export function parseBotSetting<S extends BotSettingSection>(body: unknown, section: S): BotSettingEntry<S> {
  const raw = objectOr(body);
  const reported = optStr(raw.section);
  return {
    section: (reported ?? section) as S,
    value: parseSectionValue(section, raw.value),
    version: optNum(raw.version),
    updated_at: optStr(raw.updated_at),
  };
}

// ── Transport ─────────────────────────────────────────────────────────────

const botPath = (name: string) => `/bots/${encodeURIComponent(name)}`;

/** The GET-all read: stored sections plus the list the server actually sent. */
export async function fetchBotSettings(name: string): Promise<BotSettings> {
  return parseBotSettings(await get<unknown>(`${botPath(name)}/settings`));
}

/** One section, with its version and timestamp when the Gateway reports them. */
export async function fetchBotSetting<S extends BotSettingSection>(
  name: string,
  section: S,
): Promise<BotSettingEntry<S>> {
  return parseBotSetting(await get<unknown>(`${botPath(name)}/settings/${section}`), section);
}

/**
 * Write one section. `expectedVersion` is sent only when a version was read:
 * omitting it is the contract's "no concurrency check", never a null field.
 */
export async function saveBotSetting<S extends BotSettingSection>(
  name: string,
  section: S,
  value: SectionValueMap[S],
  expectedVersion?: number | null,
): Promise<BotSettingEntry<S>> {
  const payload: { value: SectionValueMap[S]; expected_version?: number } = { value };
  if (typeof expectedVersion === "number" && Number.isFinite(expectedVersion)) {
    payload.expected_version = expectedVersion;
  }
  return parseBotSetting(
    await send<unknown>(`${botPath(name)}/settings/${section}`, "PUT", payload),
    section,
  );
}
