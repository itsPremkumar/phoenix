import type React from "react";
import { createContext, useCallback, useContext, useEffect, useRef, useState } from "react";
import {
  type BrowserSession,
  type BrowserSessionState,
  fetchBrowserSession,
  signInBrowser,
  signOutBrowser,
} from "@/lib/auth-session";
import { setHistoryOwner } from "@/lib/history-store";
import { SESSION_EXPIRED_EVENT } from "@/lib/http";
import { BrandLogo } from "./BrandLogo";
import { Btn, ErrorBox, Field, inputCls } from "./ui";

interface SessionContextValue {
  session: BrowserSession;
  signOut: () => Promise<void>;
  signingOut: boolean;
  error: string | null;
}

const SessionContext = createContext<SessionContextValue | null>(null);
export const useBrowserSession = () => useContext(SessionContext);

/** Mount private views only after the real backend accepts this browser. */
export function BrowserSessionGate({ children }: { children: React.ReactNode }) {
  const [state, setState] = useState<BrowserSessionState | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [signingOut, setSigningOut] = useState(false);
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [_retry, setRetry] = useState(0);
  const [sessionExpired, setSessionExpired] = useState(false);
  const controllerRef = useRef<AbortController | null>(null);
  const reopeningRef = useRef(false);
  const authenticatedRef = useRef(false);

  const accept = useCallback((session: BrowserSession) => {
    // Human accounts must never inherit the pre-identity local archive. The
    // original archive stays intact for explicit local-operator deployments.
    setHistoryOwner(session.kind === "service" ? null : session.id);
    authenticatedRef.current = true;
    setSessionExpired(false);
    setState({ status: "authenticated", session });
  }, []);

  /**
   * Re-read the HttpOnly cookie. A 401 from any ordinary API call is not proof
   * by itself that this browser lost its session (it can be a route-level auth
   * quirk), so the backend's own `/auth/me` verdict decides the transition.
   */
  const revalidate = useCallback(
    async (reason?: string) => {
      if (reopeningRef.current) return;
      reopeningRef.current = true;
      controllerRef.current?.abort();
      const controller = new AbortController();
      controllerRef.current = controller;
      try {
        const next = await fetchBrowserSession(
          AbortSignal.any([controller.signal, AbortSignal.timeout(15000)]),
        );
        if (controller.signal.aborted) return;
        if (next.status === "authenticated") {
          accept(next.session);
          return;
        }
        // The backend confirmed this browser is no longer signed in. Detach
        // the previous identity's local archive before its sign-in view mounts;
        // no archive is deleted here.
        setHistoryOwner(null);
        authenticatedRef.current = false;
        setSessionExpired(true);
        if (reason) setError(reason);
        setState(next);
      } catch (failure) {
        if (controller.signal.aborted) return;
        // A failed revalidation is NOT an expired session: keep the current UI
        // and show why the check could not be completed.
        setError(
          failure instanceof Error ? failure.message : "Session check could not be completed.",
        );
      } finally {
        reopeningRef.current = false;
      }
    },
    [accept],
  );

  useEffect(() => {
    const controller = new AbortController();
    controllerRef.current = controller;
    void fetchBrowserSession(AbortSignal.any([controller.signal, AbortSignal.timeout(15000)]))
      .then((next) => {
        if (controller.signal.aborted) return;
        if (next.status === "authenticated") accept(next.session);
        else {
          authenticatedRef.current = false;
          setState(next);
        }
      })
      .catch((failure: unknown) => {
        if (!controller.signal.aborted)
          setError(failure instanceof Error ? failure.message : "Cannot connect to the runtime.");
      });
    return () => {
      controller.abort();
      controllerRef.current?.abort();
    };
  }, [accept]);

  // Hours-old tabs need the same verdict a fresh tab gets. Revalidate when the
  // tab becomes visible again, and when any request reports a 401.
  useEffect(() => {
    const onVisible = () => {
      if (document.visibilityState === "visible" && authenticatedRef.current) void revalidate();
    };
    const onExpired = (event: Event) => {
      const reason = (event as CustomEvent<{ reason?: string | null }>).detail?.reason;
      void revalidate(reason ?? undefined);
    };
    document.addEventListener("visibilitychange", onVisible);
    window.addEventListener(SESSION_EXPIRED_EVENT, onExpired);
    return () => {
      document.removeEventListener("visibilitychange", onVisible);
      window.removeEventListener(SESSION_EXPIRED_EVENT, onExpired);
    };
  }, [revalidate]);

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    if (busy || state?.status !== "sign_in") return;
    controllerRef.current?.abort();
    const controller = new AbortController();
    controllerRef.current = controller;
    setBusy(true);
    setError(null);
    try {
      const session = await signInBrowser(
        email,
        password,
        state.needsSetup,
        AbortSignal.any([controller.signal, AbortSignal.timeout(30000)]),
      );
      if (!controller.signal.aborted) accept(session);
    } catch (failure) {
      if (!controller.signal.aborted) {
        setError(failure instanceof Error ? failure.message : "Sign-in could not be completed.");
        // Initialization may have succeeded even if login did not. Refresh the
        // authoritative setup state before allowing another setup attempt.
        if (state.needsSetup) {
          try {
            const next = await fetchBrowserSession(controller.signal);
            if (!controller.signal.aborted && next.status === "sign_in") setState(next);
          } catch {
            /* Keep the original failure visible; never assume setup is empty. */
          }
        }
      }
    } finally {
      setPassword("");
      if (!controller.signal.aborted) setBusy(false);
    }
  }

  async function signOut() {
    if (signingOut) return;
    setSigningOut(true);
    setError(null);
    try {
      await signOutBrowser();
      // A fresh document prevents late callbacks from the prior account from
      // writing into a different account's cache. No archive is deleted.
      window.location.reload();
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "Sign-out could not be confirmed.");
      setSigningOut(false);
    }
  }

  if (state?.status === "authenticated") {
    return (
      <SessionContext.Provider value={{ session: state.session, signOut, signingOut, error }}>
        {children}
      </SessionContext.Provider>
    );
  }

  return (
    <main className="min-h-screen flex items-center justify-center bg-background p-6">
      <section
        aria-labelledby="browser-session-title"
        className="w-full max-w-md rounded-2xl border border-border bg-card p-6 space-y-4"
      >
        <BrandLogo logoSize={32} />
        <h1 id="browser-session-title" className="text-lg font-semibold">
          {state?.status === "sign_in"
            ? state.needsSetup
              ? "Create owner account"
              : "Sign in to Phoenix"
            : "Connect to Phoenix"}
        </h1>
        {sessionExpired && (
          <output className="block rounded-lg border border-amber-500/40 bg-amber-500/10 px-3 py-2 text-sm text-amber-700">
            Your session expired. Sign in again to continue — your saved data was not deleted.
          </output>
        )}
        {/* Reserved slots for both async notices (see the retry row below):
            the read settles after mount, and unreserved rows made the centred
            card jump - the only layout shift in the production profile. */}
        <div className="min-h-12">{error && <ErrorBox message={error} />}</div>
        {!state && (
          <>
            <output className="block text-sm text-muted-foreground">
              {error
                ? "The backend has not confirmed a connection."
                : "Checking the runtime and browser session…"}
            </output>
            {/* Reserved slot: the retry row appears after the async session
                read settles, and an unreserved row made the centred card jump
                (the only layout shift in the production profile). */}
            <div className="min-h-10">
              {error && <Btn onClick={() => setRetry((value) => value + 1)}>Retry connection</Btn>}
            </div>
          </>
        )}
        {state?.status === "sign_in" && (
          <form onSubmit={(event) => void submit(event)} className="space-y-4">
            <p className="text-sm text-muted-foreground">
              {state.needsSetup
                ? "Create the first account for this installation. Existing backend records are preserved."
                : "Use your installation account. The browser receives an HttpOnly session cookie, not the machine API token."}
            </p>
            <Field label="Email">
              <input
                className={inputCls}
                type="email"
                autoComplete="username"
                required
                value={email}
                disabled={busy}
                onChange={(event) => setEmail(event.target.value)}
              />
            </Field>
            <Field label="Password">
              <input
                className={inputCls}
                type="password"
                autoComplete={state.needsSetup ? "new-password" : "current-password"}
                required
                value={password}
                disabled={busy}
                onChange={(event) => setPassword(event.target.value)}
              />
            </Field>
            <Btn type="submit" disabled={busy}>
              {busy ? "Connecting…" : state.needsSetup ? "Create account and sign in" : "Sign in"}
            </Btn>
          </form>
        )}
      </section>
    </main>
  );
}
