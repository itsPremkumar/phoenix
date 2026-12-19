"use client";
import { AlertTriangle, ArrowUpCircle, RefreshCw, Wrench } from "lucide-react";

import type React from "react";
import { useCallback, useEffect, useRef, useState } from "react";
import {
  canApplyUpdate,
  checkForEvolutionUpdate,
  type EvolutionUpdateState,
  getEvolutionUpdateState,
  recoverEvolutionUpdate,
  requestEvolutionUpdate,
  skipEvolutionUpdate,
} from "@/lib/evolution";
import { errMsg } from "@/lib/http";
import { useNoticeTimer } from "@/lib/use-notice";

/**
 * A small always-visible update control.
 *
 * It reads the *persisted* update state on mount — which performs no network
 * access — and only contacts GitHub when the operator presses the button. A
 * page load must not silently phone home to a third party.
 *
 * Honesty rules this component is built around:
 *
 * - The pill only claims an update exists when the server's own state says
 *   `UPDATE_AVAILABLE`. It never infers one from a version string.
 * - Applying requires the engine's `canApply`, not merely a newer tag. When
 *   that is false the control stays disabled and shows the server's `reason`.
 * - The three mutating routes require a real interactive admin session and
 *   answer 403 under `ALPHA_AUTH_DISABLED`. That refusal is shown
 *   verbatim; it is never retried into a fake success.
 * - A state the server did not send renders as unknown, not as "up to date".
 */
export function UpdateControl() {
  const [state, setState] = useState<EvolutionUpdateState | null>(null);
  const [loaded, setLoaded] = useState(false);
  const [busy, setBusy] = useState(false);
  const [open, setOpen] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [checkError, setCheckError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const rootRef = useRef<HTMLDivElement>(null);

  const { flash } = useNoticeTimer(setNotice, 6000);

  // Persisted state only. This route never reaches the network.
  const loadPersisted = useCallback(async () => {
    try {
      setState(await getEvolutionUpdateState());
      setCheckError(null);
      setError(null);
    } catch (err) {
      setError(`The update status could not be read. ${errMsg(err)}`);
    } finally {
      setLoaded(true);
    }
  }, []);

  useEffect(() => {
    let live = true;
    getEvolutionUpdateState().then(
      (next) => {
        if (!live) return;
        setState(next);
        setError(null);
        setLoaded(true);
      },
      (err: unknown) => {
        if (!live) return;
        setError(`The update status could not be read. ${errMsg(err)}`);
        setLoaded(true);
      },
    );
    return () => {
      live = false;
    };
  }, []);

  // Close the popover on an outside click, the same pattern NavTabs uses.
  useEffect(() => {
    if (!open) return;
    function handleClickOutside(event: MouseEvent) {
      if (rootRef.current && !rootRef.current.contains(event.target as Node)) setOpen(false);
    }
    document.addEventListener("mousedown", handleClickOutside);
    return () => document.removeEventListener("mousedown", handleClickOutside);
  }, [open]);

  const check = async () => {
    if (busy) return;
    setBusy(true);
    setError(null);
    setCheckError(null);
    try {
      const result = await checkForEvolutionUpdate();
      setState(result);
      setOpen(true);
      if (result.state === "UPDATE_AVAILABLE") {
        flash(`Update ${result.availableVersion || result.latestTag || ""} is available.`);
      } else if (result.state === "UP_TO_DATE") {
        flash(`Phoenix ${result.installedVersion || ""} is up to date.`);
      } else if (result.error) {
        setError(result.error);
      }
    } catch (err) {
      // The request never produced a server answer. The last persisted state
      // is now stale, so it must not keep reading as freshly confirmed.
      const reason = errMsg(err);
      setCheckError(reason);
      setError(`The update check did not run. ${reason}`);
    } finally {
      setBusy(false);
    }
  };

  const apply = async () => {
    if (busy || !canApplyUpdate(state)) return;
    const target = state?.availableVersion || state?.latestTag || "the verified update";
    if (!window.confirm(`Apply ${target}? Phoenix will restart and verify the checkout.`)) return;
    setBusy(true);
    setError(null);
    try {
      // `true` confirms an attended handoff only; the server still enforces
      // canApply, a clean worktree, ancestry, and post-restart health checks.
      const result = await requestEvolutionUpdate(true);
      const id = typeof result["transaction_id"] === "string" ? result["transaction_id"] : "";
      flash(
        id
          ? `Update transaction ${id} queued. Phoenix will restart and verify it.`
          : "The update was queued.",
      );
      await loadPersisted();
    } catch (err) {
      setError(`The update was not applied. ${errMsg(err)}`);
    } finally {
      setBusy(false);
    }
  };

  const skip = async () => {
    if (busy) return;
    const version = state?.availableVersion || state?.latestTag || "";
    if (!version) {
      setError("There is no verified version to skip.");
      return;
    }
    setBusy(true);
    setError(null);
    try {
      await skipEvolutionUpdate(version);
      flash(`Update ${version} will be ignored until a newer one is released.`);
      await loadPersisted();
    } catch (err) {
      setError(`The version was not skipped. ${errMsg(err)}`);
    } finally {
      setBusy(false);
    }
  };

  const recover = async () => {
    if (busy) return;
    if (
      !window.confirm(
        "Restore the backup ref from the last update attempt? The current checkout will be verified.",
      )
    )
      return;
    setBusy(true);
    setError(null);
    try {
      await recoverEvolutionUpdate();
      flash("Recovery ran. The persisted state below reflects the result.");
      await loadPersisted();
    } catch (err) {
      setError(`Recovery did not complete. ${errMsg(err)}`);
    } finally {
      setBusy(false);
    }
  };

  const current = state?.state ?? (loaded ? "unknown" : "loading");
  const available = current === "UPDATE_AVAILABLE";
  // A check that threw after the last good read is still a failed check: the
  // stale state must not keep presenting as if it had just been confirmed.
  const failed = current === "CHECK_FAILED" || checkError !== null;
  const needsRecovery = current === "RECOVERY_REQUIRED";
  const applicable = canApplyUpdate(state);
  const installed = state?.installedVersion || null;
  const skipped = state?.skippedVersions ?? [];

  const tone = failed
    ? "text-destructive"
    : available || needsRecovery
      ? "text-amber-600 dark:text-amber-400"
      : "text-muted-foreground";
  const label = !loaded
    ? "…"
    : failed
      ? "Update check failed"
      : available
        ? `Update ${state?.availableVersion || state?.latestTag || ""}`
        : needsRecovery
          ? "Update interrupted"
          : installed
            ? `v${installed}`
            : "Update";

  const title = failed
    ? checkError || state?.error || "The last update check failed."
    : available
      ? applicable
        ? `${installed || "installed"} → ${state?.availableVersion || state?.latestTag}. Click for update options.`
        : `${installed || "installed"} → ${state?.availableVersion || state?.latestTag}, but not applicable yet: ${state?.reason || "the server's safety checks have not passed"}.`
      : needsRecovery
        ? "An update stopped after staging. Recovery restores the previous checkout."
        : installed
          ? `Installed version ${installed}. Click to check GitHub for a newer release.`
          : "Check GitHub for a newer release.";

  return (
    <div ref={rootRef} className="relative inline-flex">
      {/* `min-h-6` makes the hit area a real 24px. It measured 37x21, which is
          under the threshold for a comfortable click and well under what a
          touch target needs — a header control is exactly where a mis-sized
          box is invisible until someone tries to use it. In a 56px header the
          three extra pixels change nothing visually, and `justify-center`
          keeps the label centred in the taller box. */}
      <button
        type="button"
        onClick={() => (open ? setOpen(false) : void check())}
        disabled={busy}
        aria-expanded={open}
        title={title}
        aria-label={`${label} - ${title}`}
        className={`inline-flex items-center justify-center gap-1 min-h-6 px-1.5 py-0.5 rounded-md hover:bg-muted transition-colors disabled:opacity-50 whitespace-nowrap ${tone}`}
      >
        {available && !failed ? (
          <ArrowUpCircle className={`size-3 ${busy ? "animate-spin" : ""}`} />
        ) : failed || needsRecovery ? (
          <AlertTriangle className="size-3" />
        ) : (
          <RefreshCw className={`size-3 ${busy ? "animate-spin" : ""}`} />
        )}
        <span className="text-[11px] font-medium tabular-nums">{label}</span>
      </button>

      {open && (
        <div className="absolute right-0 top-full mt-1.5 w-80 rounded-2xl border border-border/80 bg-card elev-3 z-50 p-3 space-y-2.5 text-left">
          <div>
            <p className="text-[11px] font-semibold">Software update</p>
            <p className="text-[11px] text-muted-foreground mt-0.5">
              Checks the GitHub release configured for this build.
            </p>
          </div>

          <dl className="space-y-1 text-[11px]">
            <Row label="Installed" value={installed || "not reported"} />
            <Row label="Latest tag" value={state?.latestTag || "not reported"} />
            <Row label="State" value={current} />
            {state?.checkedAt && (
              <Row label="Checked" value={new Date(state.checkedAt).toLocaleString()} />
            )}
            {state?.deploymentMode && <Row label="Deployment" value={state.deploymentMode} />}
            {state?.source && <Row label="Source" value={state.source} />}
            {skipped.length > 0 && <Row label="Skipped" value={skipped.join(", ")} />}
            {state?.backupRef && <Row label="Backup ref" value={state.backupRef} />}
            {state?.transactionId && <Row label="Transaction" value={state.transactionId} />}
          </dl>

          {state?.reason && (
            <p className="text-[11px] text-amber-600 dark:text-amber-300">{state.reason}</p>
          )}
          {state?.error && <p className="text-[11px] text-destructive">{state.error}</p>}
          {state?.stateCorrupt === true && (
            <p className="text-[11px] text-destructive">
              The persisted update state is corrupt and was not trusted, so no update state is
              claimed.
            </p>
          )}
          {error && <p className="text-[11px] text-destructive">{error}</p>}
          {notice && <p className="text-[11px] text-emerald-600 dark:text-emerald-400">{notice}</p>}

          <div className="flex items-center gap-1.5 flex-wrap pt-0.5">
            <SmallBtn onClick={() => void check()} disabled={busy}>
              <RefreshCw className={`size-3 ${busy ? "animate-spin" : ""}`} /> Check again
            </SmallBtn>
            {available && (
              <>
                <SmallBtn
                  onClick={() => void apply()}
                  disabled={busy || !applicable}
                  title={
                    applicable
                      ? "Queue the verified source update"
                      : state?.reason || "The server has not marked this update applicable."
                  }
                >
                  <ArrowUpCircle className="size-3" /> Apply
                </SmallBtn>
                <SmallBtn onClick={() => void skip()} disabled={busy}>
                  Skip this version
                </SmallBtn>
              </>
            )}
            {needsRecovery && (
              <SmallBtn onClick={() => void recover()} disabled={busy}>
                <Wrench className="size-3" /> Recover
              </SmallBtn>
            )}
          </div>

          {!applicable && available && (
            <p className="text-[11px] text-muted-foreground">
              Apply stays disabled until the server&apos;s own safety checks pass. A newer tag on
              its own is not permission to change the checkout.
            </p>
          )}
        </div>
      )}
    </div>
  );
}

function Row(props: { label: string; value: string }) {
  return (
    <div className="flex items-baseline gap-2">
      <dt className="text-muted-foreground shrink-0 w-24">{props.label}</dt>
      <dd className="font-medium break-all min-w-0">{props.value}</dd>
    </div>
  );
}

function SmallBtn(props: {
  onClick: () => void;
  disabled?: boolean;
  title?: string;
  children: React.ReactNode;
}) {
  return (
    <button
      type="button"
      onClick={props.onClick}
      disabled={props.disabled}
      title={props.title}
      className="inline-flex items-center gap-1 px-2 py-1 rounded-lg border border-border text-[11px] font-medium hover:bg-muted disabled:opacity-40 disabled:cursor-not-allowed transition-colors"
    >
      {props.children}
    </button>
  );
}
