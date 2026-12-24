/**
 * Existence-first loading for the Agent Hub page (`/bots/:name`).
 *
 * The page used to fan out every per-bot read before it knew whether the
 * handle named a bot at all. An unknown handle answered 404 from each of the
 * bot-scoped routes, and StrictMode's replayed mount effect ran the whole
 * fan-out a second time - the D-33 storm of duplicated 404s.
 *
 * Resolving the bot first turns that into one read. `GET /bots/{name}` is the
 * canonical answer to "does this bot exist" (the profile route 404s for an
 * unknown handle, where fleet-wide reads answer 200 for anything); a 404
 * settles the page as `unknown` and no sub-resource is probed. Any other
 * existence failure is *not* proof of absence, so the page keeps its
 * independent sections rather than claiming the bot is missing.
 *
 * The existence read is shared between concurrent callers (`once`, the same
 * pattern as `phoenix-link.ts`): StrictMode starts the mount effect twice
 * before the first request settles, and both must join the same request. The
 * entry is removed when it settles, so a later load is a real re-read rather
 * than a stale cached answer.
 */

import { apiFetch } from "@/lib/api-client";
import { normalizeBot } from "@/lib/bots";
import { fetchBotDetail, type BotDetailBundle } from "@/lib/bot-detail";
import type { BotProfile } from "@/types/bots";

/** What the existence read answered about one handle. */
type BotExistence =
  | { found: true; profile: BotProfile }
  /**
   * `missing` is the Gateway's 404 - the handle names no bot. Any other
   * failure leaves it false: the bot may exist and only the read failed.
   */
  | { found: false; missing: boolean; reason: string };

/** The page's landing after an existence-first load. */
export type BotDetailLoad =
  | { state: "known"; bundle: BotDetailBundle }
  | { state: "unknown"; reason: string };

/**
 * The route answered, but not with a bot profile.
 *
 * This is not the 404 ("no such bot") state and not a transport failure: the
 * response parsed as JSON but cannot name a bot, so the page must not start
 * the per-bot fan-out on it. Rejecting keeps the caller from painting a bot
 * named "unknown" out of an error envelope.
 */
export class MalformedBotPayloadError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "MalformedBotPayloadError";
  }
}

/** A JSON object, and nothing else (no arrays, null or scalars). */
function isRecord(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

/**
 * Why a profile answer cannot be used, or `null` when it names a bot.
 *
 * Accepts the same two envelopes `normalizeBot` does (a bare profile or
 * `{data: profile}`) and requires a non-blank name: an identity-less object
 * would otherwise normalize to the placeholder name "unknown" and be treated
 * as an existing bot.
 */
export function malformedProfileReason(raw: unknown): string | null {
  if (!isRecord(raw)) return "the answer was not a JSON object";
  const source = isRecord(raw["data"]) ? raw["data"] : raw;
  const name = source["name"];
  if (typeof name !== "string" || name.trim() === "") return "the answer carried no bot name";
  return null;
}

const inFlight = new Map<string, Promise<BotExistence>>();

function reasonOf(error: unknown): string {
  return error instanceof Error && error.message ? error.message : String(error);
}

/** The HTTP status an api failure carries, when it carries one. */
function statusOf(error: unknown): number | null {
  const status = (error as { status?: unknown } | null)?.status;
  return typeof status === "number" ? status : null;
}

/**
 * One existence read per handle at a time.
 *
 * Concurrent callers for the same handle (StrictMode's replay, or a refresh
 * pressed while the first read is in flight) join one request; the entry is
 * dropped on settle so the next call re-reads.
 */
function readBotExistence(name: string): Promise<BotExistence> {
  const key = name.trim().toLowerCase();
  const pending = inFlight.get(key);
  if (pending) return pending;
  const started = (async (): Promise<BotExistence> => {
    try {
      const res = await apiFetch(`/bots/${encodeURIComponent(name)}`);
      const raw: unknown = await res.json();
      const malformed = malformedProfileReason(raw);
      if (malformed !== null || !isRecord(raw)) {
        throw new MalformedBotPayloadError(
          `GET /bots/${name} answered with a malformed profile: ${malformed ?? "the answer was not a JSON object"}`,
        );
      }
      return { found: true, profile: normalizeBot(raw) };
    } catch (error) {
      // A malformed answer is a contract failure the page must see, not a
      // "maybe missing" the sections can be mounted over.
      if (error instanceof MalformedBotPayloadError) throw error;
      return { found: false, missing: statusOf(error) === 404, reason: reasonOf(error) };
    } finally {
      inFlight.delete(key);
    }
  })();
  inFlight.set(key, started);
  return started;
}

/**
 * Resolve the bot once, then load its survey only if it exists.
 *
 * `isCurrent` is consulted between the two steps: a mount superseded while
 * the existence read was in flight (StrictMode's replay, or a route change)
 * returns `null` instead of starting a fan-out nobody will render.
 */
export async function loadBotDetail(
  name: string,
  isCurrent: () => boolean = () => true,
): Promise<BotDetailLoad | null> {
  const existence = await readBotExistence(name);
  if (!isCurrent()) return null;
  if (!existence.found && existence.missing) {
    return { state: "unknown", reason: existence.reason };
  }
  const bundle = await fetchBotDetail(name);
  if (!isCurrent()) return null;
  return { state: "known", bundle };
}
