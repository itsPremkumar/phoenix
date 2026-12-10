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
   * In-flight state. Sets `aria-busy`, disables the control and shows a
   * spinner, so a click cannot fire the same action twice.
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
    ...rest
  },
  ref,
) {
  return (
    <button
      ref={ref}
      type={type}
      data-slot="button"
      data-variant={variant}
      data-size={size}
      aria-busy={loading || undefined}
      disabled={disabled || loading}
      className={cn(BASE, VARIANT[variant], SIZE[size], className)}
      {...rest}
    >
      {loading && <Loader2 aria-hidden="true" className="size-4 animate-spin" />}
      {children}
    </button>
  );
});
