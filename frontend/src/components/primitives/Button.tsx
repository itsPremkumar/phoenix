import * as React from "react";
import { Loader2 } from "lucide-react";
import { cn } from "@/lib/utils";

export type ButtonVariant = "primary" | "secondary" | "ghost" | "danger" | "link";
export type ButtonSize = "sm" | "md" | "icon";

export interface ButtonProps extends React.ButtonHTMLAttributes<HTMLButtonElement> {
  /** Visual weight. `link` renders inline text that behaves like an anchor. */
  variant?: ButtonVariant;
  size?: ButtonSize;
  /**
   * In-flight state. Sets `aria-busy` and `aria-disabled`, shows a spinner and
   * refuses activation, so a click cannot fire the same action twice - without
   * removing the control from the tab order (see the component docs).
   */
  loading?: boolean;
}

const BASE =
  "inline-flex items-center justify-center gap-2 whitespace-nowrap font-semibold transition-colors dur-fast disabled:pointer-events-none disabled:opacity-50";

// Filled variants pair a solid agent tone with the canvas as the ink: in light
// mode that is dark-on-light, in dark mode light-on-dark, so the inversion
// follows the theme instead of hard-coding a white that disappears.
const VARIANT: Record<ButtonVariant, string> = {
  primary: "bg-agent-ink-primary text-agent-surface-canvas hover:opacity-90",
  secondary:
    "border border-agent-line-default bg-agent-surface-raised text-agent-ink-primary hover:bg-agent-surface-overlay",
  ghost: "text-agent-ink-secondary hover:bg-agent-surface-raised hover:text-agent-ink-primary",
  danger: "bg-agent-status-error text-agent-surface-canvas hover:opacity-90",
  link: "text-agent-accent-1 underline-offset-4 hover:underline",
};

const SIZE: Record<ButtonSize, string> = {
  sm: "h-8 rounded-lg px-3 text-xs",
  md: "h-10 rounded-xl px-4 text-sm",
  icon: "size-10 rounded-xl",
};

/**
 * The one button. `type` defaults to `button` because a bare `<button>` inside
 * a form defaults to `submit`, which has caused more accidental submits than
 * any styling mistake.
 *
 * `loading` does not set the native `disabled` attribute. Disabling the control
 * that has focus moves focus to `<body>`, so a keyboard user who submits a form
 * loses their place in the dialog they are still looking at. The button stays
 * focusable and `aria-disabled` states the same fact to assistive tech; the
 * click guard is the actual block. `disabled` (the caller's own prop) is still
 * native.
 */
export const Button = React.forwardRef<HTMLButtonElement, ButtonProps>(function Button(
  {
    variant = "primary",
    size = "md",
    loading = false,
    disabled,
    className,
    children,
    type = "button",
    onClick,
    ...rest
  },
  ref,
) {
  const inert = disabled === true || loading;
  return (
    <button
      ref={ref}
      type={type}
      data-slot="button"
      data-variant={variant}
      data-size={size}
      data-loading={loading || undefined}
      aria-busy={loading || undefined}
      aria-disabled={inert || undefined}
      disabled={disabled}
      onClick={(event) => {
        // A loading button is inert, not absent: Enter/Space on it must not
        // start the action a second time.
        if (loading) {
          event.preventDefault();
          return;
        }
        onClick?.(event);
      }}
      className={cn(
        BASE,
        VARIANT[variant],
        SIZE[size],
        loading && "opacity-50 cursor-progress",
        className,
      )}
      {...rest}
    >
      {loading && <Loader2 aria-hidden="true" className="size-4 animate-spin" />}
      {children}
    </button>
  );
});
