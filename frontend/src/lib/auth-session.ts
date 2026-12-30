import { ApiClientError, apiFetch } from "./api-client";

/** The backend's measured identity; no roles or names are inferred locally. */
export interface BrowserSession {
  id: string;
  kind: string;
  email: string | null;
  display_name: string | null;
  roles: string[];
}

export type BrowserSessionState =
  { status: "authenticated"; session: BrowserSession } | { status: "sign_in"; needsSetup: boolean };

export function parseBrowserSession(body: unknown): BrowserSession {
  if (!body || typeof body !== "object")
    throw new Error("The runtime returned an unreadable identity.");
  const value = body as Record<string, unknown>;
  if (
    value["authenticated"] !== true ||
    typeof value["id"] !== "string" ||
    !/^[A-Za-z0-9_-]{1,160}$/.test(value["id"]) ||
    typeof value["kind"] !== "string" ||
    !Array.isArray(value["roles"]) ||
    !value["roles"].every((role) => typeof role === "string")
  ) {
    throw new Error("The runtime did not confirm an authenticated identity.");
  }
  return {
    id: value["id"],
    kind: value["kind"],
    roles: value["roles"],
    email: typeof value["email"] === "string" ? value["email"] : null,
    display_name: typeof value["display_name"] === "string" ? value["display_name"] : null,
  };
}

export async function fetchBrowserSession(signal?: AbortSignal): Promise<BrowserSessionState> {
  try {
    const response = await apiFetch("/api/v1/auth/me", signal ? { signal } : {});
    return { status: "authenticated", session: parseBrowserSession(await response.json()) };
  } catch (error) {
    // A network/storage failure is not proof that an installation needs setup.
    if (!(error instanceof ApiClientError) || error.status !== 401) throw error;
    const response = await apiFetch("/api/v1/auth/setup-status", signal ? { signal } : {});
    const value: unknown = await response.json();
    if (
      !value ||
      typeof value !== "object" ||
      typeof (value as Record<string, unknown>)["needs_setup"] !== "boolean"
    ) {
      throw new Error("The runtime did not report its account setup status.");
    }
    return { status: "sign_in", needsSetup: (value as { needs_setup: boolean }).needs_setup };
  }
}

export async function signInBrowser(
  email: string,
  password: string,
  needsSetup = false,
  signal?: AbortSignal,
): Promise<BrowserSession> {
  const init: RequestInit = {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ email: email.trim(), password }),
    ...(signal ? { signal } : {}),
  };
  if (needsSetup) await apiFetch("/api/v1/auth/initialize", init);
  await apiFetch("/api/v1/auth/login/local", init);
  // The login body is not session evidence: the browser must actually retain
  // the HttpOnly cookie, and the next authenticated read must resolve it.
  const verified = await fetchBrowserSession(signal);
  if (verified.status !== "authenticated" || verified.session.kind !== "session") {
    throw new Error(
      "Sign-in returned, but the browser session was not accepted. Check the runtime's cookie/HTTPS configuration.",
    );
  }
  return verified.session;
}

export async function signOutBrowser(): Promise<void> {
  await apiFetch("/api/v1/auth/logout", { method: "POST" });
  try {
    await apiFetch("/api/v1/auth/me");
  } catch (error) {
    if (error instanceof ApiClientError && error.status === 401) return;
    throw error;
  }
  throw new Error("The runtime still accepts this browser session; sign-out was not confirmed.");
}
