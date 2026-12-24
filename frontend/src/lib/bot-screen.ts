/**
 * The per-bot screen read (`GET /api/bots/{name}/screen`), normalized.
 *
 * The panel used to cast the JSON body straight to its interface
 * (`(await res.json()) as BotScreenStatus`). A cast checks nothing: a Gateway
 * that answered with a missing or differently-typed field produced
 * `undefined.trim()` at render time, and an absent `takeover_active` silently
 * became "no human takeover" because the cast promised a boolean.
 *
 * Every field here is read explicitly. `takeover_active` stays
 * `boolean | null`: an unreported takeover state is unknown, never "off".
 */

import { asRecord, optBool, optStr } from "./api-envelope";

/** One answer from the screen route, as the panel renders it. */
export interface BotScreenStatus {
  bot_id: string | null;
  bot_name: string | null;
  /** The bot's own state word, verbatim; null when it was not reported. */
  bot_state: string | null;
  /** Whether a human holds the screen; null when the Gateway did not say. */
  takeover_active: boolean | null;
  takeover_by: string | null;
  takeover_at: string | null;
  active_thread_id: string | null;
  stream_url: string | null;
}

/** Map one screen answer (exported for tests). Never invents a field. */
export function normalizeBotScreenStatus(raw: unknown): BotScreenStatus {
  const row = asRecord(raw) ?? {};
  return {
    bot_id: optStr(row["bot_id"]),
    bot_name: optStr(row["bot_name"]),
    bot_state: optStr(row["bot_state"]),
    takeover_active: optBool(row["takeover_active"]),
    takeover_by: optStr(row["takeover_by"]),
    takeover_at: optStr(row["takeover_at"]),
    active_thread_id: optStr(row["active_thread_id"]),
    stream_url: optStr(row["stream_url"]),
  };
}
