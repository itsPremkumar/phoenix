"use client";

import { Search, X } from "lucide-react";
import * as React from "react";
import { cn } from "@/lib/utils";

interface SearchFieldBaseProps
  extends Omit<
    React.InputHTMLAttributes<HTMLInputElement>,
    "type" | "value" | "defaultValue" | "onChange"
  > {
  value: string;
  onChange: (value: string) => void;
  /** Visible label. Renders a real `<label>`; omit it and pass `aria-label`. */
  label?: string;
  /** Accessible name of the clear button. Defaults to "Clear search". */
  clearLabel?: string;
  /** Called after the field is cleared, for a parent that owns the query. */
  onClear?: () => void;
}

/**
 * The field must have a name. Either a visible `label` or an `aria-label` is
 * required by the type, because a search box with no name is announced as an
 * unnamed edit field and is useless to a screen reader.
 */
export type SearchFieldProps = SearchFieldBaseProps &
  ({ label: string } | { "aria-label": string });

/**
 * A search input with a named clear control.
 *
 * Escape clears a non-empty field; an empty field lets Escape bubble so a
 * surrounding dialog can still close. The native WebKit cancel button is
 * hidden so there is exactly one clear affordance, and the consumer owns the
 * query state through `value`/`onChange`.
 */
export const SearchField = React.forwardRef<HTMLInputElement, SearchFieldProps>(
  function SearchField(
    {
      value,
      onChange,
      label,
      clearLabel = "Clear search",
      onClear,
      className,
      id: idProp,
      onKeyDown,
      ...rest
    },
    ref,
  ) {
    // A caller-supplied id must be the one the label points at; the generated id
    // is only a fallback. Using the generated id for `htmlFor` while the input
    // kept the caller's id left the label targeting nothing.
    const generatedId = React.useId();
    const inputId = idProp ?? generatedId;

    const clear = () => {
      onChange("");
      onClear?.();
    };

    return (
      <div data-slot="search-field" className={cn("flex flex-col gap-1", className)}>
        {label ? (
          <label htmlFor={inputId} className="text-xs font-semibold text-agent-ink-secondary">
            {label}
          </label>
        ) : null}
        <div className="relative flex items-center">
          <Search
            aria-hidden="true"
            className="pointer-events-none absolute left-2.5 size-3.5 text-agent-ink-tertiary"
          />
          <input
            ref={ref}
            id={inputId}
            type="search"
            value={value}
            onChange={(event) => onChange(event.target.value)}
            onKeyDown={(event) => {
              onKeyDown?.(event);
              if (event.key === "Escape" && value && !event.defaultPrevented) {
                event.preventDefault();
                clear();
              }
            }}
            className="w-full rounded-xl border border-agent-line-default bg-agent-surface-canvas py-1.5 pl-8 pr-8 text-xs text-agent-ink-primary placeholder:text-agent-ink-tertiary [&::-webkit-search-cancel-button]:hidden"
            {...rest}
          />
          {value ? (
            <button
              type="button"
              onClick={clear}
              aria-label={clearLabel}
              className="absolute right-1 inline-flex size-6 items-center justify-center rounded-md text-agent-ink-tertiary hover:bg-agent-surface-raised hover:text-agent-ink-primary focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-agent-line-focus focus-visible:ring-offset-2 focus-visible:ring-offset-agent-surface-canvas"
            >
              <X aria-hidden="true" className="size-3.5" />
            </button>
          ) : null}
        </div>
      </div>
    );
  },
);
