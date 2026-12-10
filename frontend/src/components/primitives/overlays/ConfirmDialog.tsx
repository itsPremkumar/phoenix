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

  React.useEffect(() => {
    if (open) return undefined;
    setPending(false);
    setError(null);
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
    setPending(true);
    setError(null);
    try {
      await onConfirm();
    } catch (cause) {
      // Deliberately does not close: the user needs to read the failure and
      // decide whether to retry or cancel.
      setError(messageOf(cause));
    } finally {
      setPending(false);
    }
  };

  return (
    <Dialog
      open={open}
      onClose={onCancel}
      title={title}
      {...(description === undefined ? {} : { description })}
      size="sm"
      footer={
        <div data-slot="confirm-dialog-actions" className="flex items-center justify-end gap-2">
          <Button ref={cancelRef} variant="secondary" onClick={onCancel}>
            {cancelLabel}
          </Button>
          <Button
            ref={confirmRef}
            variant={destructive ? "danger" : "primary"}
            loading={pending}
            onClick={handleConfirm}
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
