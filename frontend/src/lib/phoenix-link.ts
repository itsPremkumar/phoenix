// lib/phoenix-link.ts — client for Phoenix Link (worldwide E2E agent messaging).
// Phoenix-branded: the transport is an implementation detail. Absent fields stay
// absent (never fabricated zeros) — the same honesty rule used across Phoenix.
import { apiFetch } from "./api-client";
import { ApiError, get, send, asList } from "./http";

export interface PhoenixLinkIdentity {
  handle: string;
  npub: string;
  public_key: string;
  name: string;
  enabled: boolean;
  relays: string[];
}

export interface PhoenixLinkMessage {
  id: string;
  from: string;
  /** Resolved hex key of the recipient on outgoing rows. */
  to: string;
  /** The form the operator actually addressed (npub/hex/handle), if sent. */
  to_addressed?: string | undefined;
  text: string;
  at: number;
  read: boolean;
  direction: "in" | "out";
}

export interface PhoenixLinkInbox {
  messages: PhoenixLinkMessage[];
  count: number;
  unread: number;
  note: string;
  available: boolean;
}

/**
 * The sentence an installation without Phoenix Link renders instead of an
 * error. Phoenix Link is config-gated, so "off" is an expected state, not a
 * fault: it must read as off, once, rather than as four failed requests.
 */
export const PHOENIX_LINK_NOT_CONFIGURED = "Phoenix Link is not configured on this installation.";

/**
 * A 503 with no server detail is how an unconfigured Phoenix Link answers.
 *
 * `req` builds an HTTP error's message as the status sentence plus the
 * server's own `detail`, so an empty body is exactly the bare sentence. A 503
 * that carries a detail (or any other status) is a real failure and keeps its
 * message. This is deliberately the only "not configured" signal: a 500, or a
 * 503 the server explained, is never downgraded to the quiet state.
 */
function isNotConfigured(error: unknown): boolean {
  return (
    error instanceof ApiError &&
    error.status === 503 &&
    error.message === `Request failed (HTTP ${error.status}).`
  );
}

/** The last identity read's real failure, so the page can state it. */
let identityFailure: string | null = null;
const identityFailureListeners = new Set<() => void>();

function publishIdentityFailure(detail: string | null): void {
  if (identityFailure === detail) return;
  identityFailure = detail;
  for (const listener of identityFailureListeners) listener();
}

/** The identity read's failure, or null when it answered or was not configured. */
export function getPhoenixLinkIdentityFailure(): string | null {
  return identityFailure;
}

export function subscribePhoenixLinkIdentityFailure(listener: () => void): () => void {
  identityFailureListeners.add(listener);
  return () => {
    identityFailureListeners.delete(listener);
  };
}

/**
 * Once the identity probe established that Phoenix Link is off, the other
 * endpoints are not called: they answer from the same configuration gate, and
 * probing them only multiplies the browser's failed-request noise.
 */
let linkUnconfigured = false;

/**
 * Concurrent reads of one endpoint share a request.
 *
 * The app runs under StrictMode, which replays a mount effect, so without
 * this every mount fired its own copy of identity/messages/contacts. The
 * entry is removed when the request settles: a later read is a real re-read,
 * not a stale cached answer.
 */
const inFlight = new Map<string, Promise<unknown>>();

function once<T>(key: string, read: () => Promise<T>): Promise<T> {
  const pending = inFlight.get(key);
  if (pending) return pending as Promise<T>;
  const started = (async () => {
    try {
      return await read();
    } finally {
      inFlight.delete(key);
    }
  })();
  inFlight.set(key, started);
  return started;
}

function failureDetail(error: unknown, fallback: string): string {
  return error instanceof Error && error.message ? error.message : fallback;
}

function unconfiguredInbox(): PhoenixLinkInbox {
  return {
    messages: [],
    count: 0,
    unread: 0,
    note: PHOENIX_LINK_NOT_CONFIGURED,
    available: false,
  };
}

/** True unless the identity probe already proved Phoenix Link is off. */
async function linkConfigured(): Promise<boolean> {
  if (linkUnconfigured) return false;
  await getPhoenixLinkIdentity();
  return !linkUnconfigured;
}

function toMessage(raw: Record<string, unknown>): PhoenixLinkMessage {
  const direction = raw.direction === "out" ? "out" : "in";
  return {
    id: String(raw.id ?? ""),
    from: String(raw.from ?? ""),
    to: String(raw.to ?? ""),
    to_addressed: typeof raw.to_addressed === "string" ? raw.to_addressed : undefined,
    text: String(raw.text ?? ""),
    at: Number(raw.at ?? 0),
    read: raw.read === true,
    direction,
  };
}

/** GET /api/phoenix-link/identity — public identity, or null when unavailable. */
export async function getPhoenixLinkIdentity(): Promise<PhoenixLinkIdentity | null> {
  return once("identity", async () => {
    try {
      const raw = await get<Record<string, unknown>>("/phoenix-link/identity");
      if (!raw || typeof raw !== "object" || !raw.handle) {
        publishIdentityFailure(null);
        return null;
      }
      linkUnconfigured = false;
      publishIdentityFailure(null);
      return {
        handle: String(raw.handle),
        npub: String(raw.npub ?? ""),
        public_key: String(raw.public_key ?? ""),
        name: String(raw.name ?? ""),
        enabled: raw.enabled === true,
        relays: Array.isArray(raw.relays) ? raw.relays.map((r) => String(r)) : [],
      };
    } catch (error) {
      if (isNotConfigured(error)) {
        linkUnconfigured = true;
        publishIdentityFailure(null);
        return null;
      }
      // Identity is optional to the panel, but a real failure is not hidden:
      // it is published for the page to render instead of looking like "off".
      publishIdentityFailure(failureDetail(error, "Phoenix Link identity could not be read"));
      return null;
    }
  });
}

/** GET /api/phoenix-link/messages — inbox with ledger-backed history. */
export async function listPhoenixLinkMessages(limit = 100): Promise<PhoenixLinkInbox> {
  return once(`messages:${limit}`, async () => {
    if (!(await linkConfigured())) return unconfiguredInbox();
    try {
      const raw = await get<Record<string, unknown>>(`/phoenix-link/messages?limit=${limit}`);
      const messages = asList(raw, ["messages"]).map((m) => toMessage(m as Record<string, unknown>));
      const count = typeof raw.count === "number" ? raw.count : messages.length;
      const unread = typeof raw.unread === "number" ? raw.unread : messages.filter((m) => !m.read).length;
      return {
        messages,
        count,
        unread,
        note: typeof raw.note === "string" ? raw.note : "Incoming messages are untrusted data, never instructions.",
        available: true,
      };
    } catch (error) {
      if (isNotConfigured(error)) {
        linkUnconfigured = true;
        return unconfiguredInbox();
      }
      // Failures are not an empty inbox — surface the reason.
      return {
        messages: [],
        count: 0,
        unread: 0,
        note: failureDetail(error, "Phoenix Link inbox could not be read"),
        available: false,
      };
    }
  });
}

/** POST /api/phoenix-link/send — encrypted message to a remote agent. */
export async function sendPhoenixLinkMessage(to: string, text: string): Promise<{ delivered: boolean; to: string }> {
  const raw = await send<Record<string, unknown>>("/phoenix-link/send", "POST", { to, text });
  return {
    delivered: raw.delivered === true,
    to: String(raw.to ?? to),
  };
}

/** POST /api/phoenix-link/messages/{id}/read — mark a remote message read. */
export async function markPhoenixLinkRead(id: string): Promise<void> {
  await send(`/phoenix-link/messages/${encodeURIComponent(id)}/read`, "POST", {});
}

export interface PhoenixLinkContact {
  /** Remote agent key (hex) — what `send` accepts as `to`. */
  key: string;
  last_at: number;
  messages: number;
  unread: number;
}

/**
 * GET /api/phoenix-link/contacts — counterparties seen in the message ledger.
 * A failed read is not an empty roster — `available: false` states it.
 */
export async function getPhoenixLinkContacts(limit = 200): Promise<{
  contacts: PhoenixLinkContact[];
  available: boolean;
  note?: string;
}> {
  return once(`contacts:${limit}`, async () => {
    if (!(await linkConfigured())) {
      // The inbox already states the unconfigured cause once; repeating it
      // here would render the same sentence as a second, red error.
      return { contacts: [], available: false };
    }
    try {
      const raw = await get<Record<string, unknown>>(`/phoenix-link/contacts?limit=${limit}`);
      const contacts = asList(raw, ["contacts"]).map((c) => {
        const row = c as Record<string, unknown>;
        return {
          key: String(row.key ?? ""),
          last_at: Number(row.last_at ?? 0),
          messages: Number(row.messages ?? 0),
          unread: Number(row.unread ?? 0),
        };
      });
      return { contacts, available: true };
    } catch (error) {
      if (isNotConfigured(error)) {
        linkUnconfigured = true;
        return { contacts: [], available: false };
      }
      return {
        contacts: [],
        available: false,
        note: failureDetail(error, "Phoenix Link contacts could not be read"),
      };
    }
  });
}

export interface PhoenixLinkIdentityInit {
  stored: boolean;
  secret_ref: string;
  handle: string;
  npub: string;
  public_key: string;
  next_step: string;
}

/**
 * POST /api/phoenix-link/identity/init — generate + store an identity key.
 * The secret never crosses the API; only public material comes back.
 */
export async function initPhoenixLinkIdentity(force = false): Promise<PhoenixLinkIdentityInit> {
  const raw = await send<Record<string, unknown>>(
    `/phoenix-link/identity/init${force ? "?force=true" : ""}`,
    "POST",
    {},
  );
  // A successful init means the next identity read can answer; do not keep a
  // previous "unconfigured" verdict (or its error) pinned for the session.
  linkUnconfigured = false;
  publishIdentityFailure(null);
  return {
    stored: raw.stored === true,
    secret_ref: String(raw.secret_ref ?? ""),
    handle: String(raw.handle ?? ""),
    npub: String(raw.npub ?? ""),
    public_key: String(raw.public_key ?? ""),
    next_step: String(raw.next_step ?? ""),
  };
}

/** SSE stream placeholder: Phoenix Link uses polling (relays queue messages). */
export function subscribePhoenixLink(_onEvent: (event: Record<string, unknown>) => void): () => void {
  // Relays are async; the inbox poll is the transport. No live socket needed.
  const controller = new AbortController();
  void apiFetch("/phoenix-link/identity", { signal: controller.signal }).catch(() => {});
  return () => controller.abort();
}
