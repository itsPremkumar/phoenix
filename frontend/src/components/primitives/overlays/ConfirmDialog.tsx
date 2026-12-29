import * as React from "react";
import { Button } from "../Button";
import { Dialog } from "./Dialog";

export interface ConfirmDialogProps {
  open: boolean;
  onCancel: () => void;
  onConfirm: () => void | Promise<void>;
  title: string;
  description?: string;
  confirmLabel?: string;
  cancelLabel?: string;
  destructive?: boolean;
}

export interface PendingAction {
  title: string;
  description?: string;
  confirmLabel?: string;
  destructive?: boolean;
  run: () => Promise<unknown>;
}

/** Turn an arbitrary rejection reason into a sentence a person can act on. */
function messageOf(cause: unknown): string {
  if (cause instanceof Error && cause.message.trim().length > 0) return cause.message;
  if (typeof cause === "string" && cause.trim().length > 0) return cause;
  return "The action could not be completed.";
}

/**
 * A confirmation built on `Dialog`.
 *
 * `onConfirm` may be async. While it is in flight the confirm button is
 * disabled and carries a busy label; if it rejects, the dialog stays open and
 * the reason is announced inline. Closing on success is the caller's job: it
 * owns `open` and usually flips it inside `onConfirm`.
 *
 * Cancel is gated while the action is in flight: Escape, a backdrop click,
 * the header ✕ and the Cancel button all run through `requestCancel`, which
 * ignores them until the promise settles. A destructive action that has
 * already been sent cannot be taken back by closing its dialog, and letting
 * the dialog close used to reset `pending` - so reopening offered a second
 * confirm of the same action while the first was still running. The pending
 * flag is only cleared by the promise's own `finally` (or by close once
 * nothing is in flight), never by the `open` transition.
 *
 * Focus policy: a destructive action focuses **Cancel** first, because the
 * default action must be the safe one; everything else focuses **Confirm**.
 * The frame is deferred because `Dialog`'s focus trap also schedules its
 * autofocus on the next frame - this effect runs after the trap's (child
 * effects fire before parent effects), so our frame lands second and wins.
 */
export function ConfirmDialog({
  open,
  onCancel,
  onConfirm,
  title,
  description,
  confirmLabel = "Confirm",
  cancelLabel = "Cancel",
  destructive = false,
}: ConfirmDialogProps): React.ReactElement | null {
  const [pending, setPending] = React.useState(false);
  const [error, setError] = React.useState<string | null>(null);
  const cancelRef = React.useRef<HTMLButtonElement>(null);
  const confirmRef = React.useRef<HTMLButtonElement>(null);
  // The synchronous truth for the re-entry and cancel gates. State updates are
  // not visible to handlers in the same tick, so a second click (or a Cancel
  // press) before the re-render must read the ref, not `pending`.
  const pendingRef = React.useRef(false);
  // Read by the promise's `finally`, which can land after the caller closed
  // the dialog: a rejection from a dismissed attempt must not paint its error
  // on the next open.
  const openRef = React.useRef(open);
  // Synced after commit, never during render: the promise's finally reads it.
  React.useEffect(() => {
    openRef.current = open;
  }, [open]);

  const requestCancel = React.useCallback(() => {
    if (pendingRef.current) return;
    onCancel();
  }, [onCancel]);

  // Clearing on the closed -> open transition is derived during render (the
  // documented adjust-state-on-prop-change pattern), so a rejection from a
  // dismissed attempt can never paint on the next open.
  const [wasOpen, setWasOpen] = React.useState(open);
  if (open !== wasOpen) {
    setWasOpen(open);
    if (open) setError(null);
  }

  // Never reset an in-flight action from the open transition: the promise
  // still owns `pending`, and clearing it here is exactly what allowed a
  // second confirm of the same action after a dismiss.
  React.useEffect(() => {
    if (open) return undefined;
    if (!pendingRef.current) setPending(false);
    return undefined;
  }, [open]);

  React.useEffect(() => {
    if (!open) return undefined;
    const frame = requestAnimationFrame(() => {
      const target = destructive ? cancelRef.current : confirmRef.current;
      target?.focus();
    });
    return () => cancelAnimationFrame(frame);
  }, [open, destructive]);

  const handleConfirm = async () => {
    if (pendingRef.current) return;
    pendingRef.current = true;
    setPending(true);
    setError(null);
    try {
      await onConfirm();
    } catch (cause) {
      // Deliberately does not close: the user needs to read the failure and
      // decide whether to retry or cancel.
      setError(messageOf(cause));
    } finally {
      pendingRef.current = false;
      setPending(false);
      if (!openRef.current) setError(null);
    }
  };

  return (
    <Dialog
      open={open}
      onClose={requestCancel}
      title={title}
      {...(description === undefined ? {} : { description })}
      size="sm"
      footer={
        <div data-slot="confirm-dialog-actions" className="flex items-center justify-end gap-2">
          <Button ref={cancelRef} variant="secondary" onClick={requestCancel} disabled={pending}>
            {cancelLabel}
          </Button>
          <Button
            ref={confirmRef}
            variant={destructive ? "danger" : "primary"}
            loading={pending}
            onClick={() => {
              void handleConfirm();
            }}
          >
            {pending ? "Working…" : confirmLabel}
          </Button>
        </div>
      }
    >
      {error ? (
        <p
          role="alert"
          className="rounded-lg border border-agent-status-error px-3 py-2 text-sm text-agent-status-error"
        >
          {error}
        </p>
      ) : null}
    </Dialog>
  );
}

/** Render a pending action using the shared dialog and close it after success. */
export function PendingActionDialog(props: {
  pending: PendingAction | null;
  onClose: () => void;
  forceDestructive?: boolean;
}): React.ReactElement | null {
  const pending = props.pending;
  return (
    <ConfirmDialog
      open={pending !== null}
      onCancel={props.onClose}
      onConfirm={async () => {
        if (!pending) return;
        await pending.run();
        props.onClose();
      }}
      title={pending?.title ?? ""}
      {...(pending?.description === undefined ? {} : { description: pending.description })}
      confirmLabel={pending?.confirmLabel ?? "Confirm"}
      destructive={props.forceDestructive === true || pending?.destructive === true}
    />
  );
}
