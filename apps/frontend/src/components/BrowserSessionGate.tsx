import React, { createContext, useContext, useEffect, useRef, useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { BrandLogo } from "./BrandLogo";
import { Btn, ErrorBox, Field, inputCls } from "./ui";
import { fetchBrowserSession, signInBrowser, signOutBrowser, type BrowserSession, type BrowserSessionState } from "@/lib/auth-session";
import { setHistoryOwner } from "@/lib/history-store";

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
  const [retry, setRetry] = useState(0);
  const controllerRef = useRef<AbortController | null>(null);
  const queryClient = useQueryClient();

  function accept(session: BrowserSession) {
    // Human accounts must never inherit the pre-identity local archive. The
    // original archive stays intact for explicit local-operator deployments.
    setHistoryOwner(session.kind === "service" ? null : session.id);
    setState({ status: "authenticated", session });
  }

  useEffect(() => {
    const controller = new AbortController();
    controllerRef.current = controller;
    setError(null);
    void fetchBrowserSession(AbortSignal.any([controller.signal, AbortSignal.timeout(15000)])).then((next) => {
      if (controller.signal.aborted) return;
      if (next.status === "authenticated") accept(next.session);
      else setState(next);
    }).catch((failure: unknown) => {
      if (!controller.signal.aborted) setError(failure instanceof Error ? failure.message : "Cannot connect to the runtime.");
    });
    return () => { controller.abort(); controllerRef.current?.abort(); };
  }, [retry]);

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    if (busy || state?.status !== "sign_in") return;
    controllerRef.current?.abort();
    const controller = new AbortController();
    controllerRef.current = controller;
    setBusy(true);
    setError(null);
    try {
      const session = await signInBrowser(email, password, state.needsSetup,
        AbortSignal.any([controller.signal, AbortSignal.timeout(30000)]));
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
          } catch { /* Keep the original failure visible; never assume setup is empty. */ }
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
      await queryClient.cancelQueries();
      queryClient.clear();
      // A fresh document prevents late callbacks from the prior account from
      // writing into a different account's cache. No archive is deleted.
      window.location.reload();
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "Sign-out could not be confirmed.");
      setSigningOut(false);
    }
  }

  if (state?.status === "authenticated") {
    return <SessionContext.Provider value={{ session: state.session, signOut, signingOut, error }}>{children}</SessionContext.Provider>;
  }

  return (
    <main className="min-h-screen flex items-center justify-center bg-background p-6">
      <section aria-labelledby="browser-session-title" className="w-full max-w-md rounded-2xl border border-border bg-card p-6 space-y-4">
        <BrandLogo logoSize={32} />
        <h1 id="browser-session-title" className="text-lg font-semibold">
          {state?.status === "sign_in" ? state.needsSetup ? "Create owner account" : "Sign in to Phoenix" : "Connect to Phoenix"}
        </h1>
        {error && <ErrorBox message={error} />}
        {!state && (
          <>
            <p role="status" className="text-sm text-muted-foreground">{error ? "The backend has not confirmed a connection." : "Checking the runtime and browser session…"}</p>
            {error && <Btn onClick={() => setRetry((value) => value + 1)}>Retry connection</Btn>}
          </>
        )}
        {state?.status === "sign_in" && (
          <form onSubmit={(event) => void submit(event)} className="space-y-4">
            <p className="text-sm text-muted-foreground">{state.needsSetup
              ? "Create the first account for this installation. Existing backend records are preserved."
              : "Use your installation account. The browser receives an HttpOnly session cookie, not the machine API token."}</p>
            <Field label="Email"><input className={inputCls} type="email" autoComplete="username" required value={email} disabled={busy} onChange={(event) => setEmail(event.target.value)} /></Field>
            <Field label="Password"><input className={inputCls} type="password" autoComplete={state.needsSetup ? "new-password" : "current-password"} required value={password} disabled={busy} onChange={(event) => setPassword(event.target.value)} /></Field>
            <Btn type="submit" disabled={busy}>{busy ? "Connecting…" : state.needsSetup ? "Create account and sign in" : "Sign in"}</Btn>
          </form>
        )}
      </section>
    </main>
  );
}
