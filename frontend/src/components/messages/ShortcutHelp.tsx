"use client";

// The `?` affordance: the keyboard map as an accessible disclosure.
//
// Not a native `title` - a tooltip is unreachable by keyboard and invisible to
// touch - but a real button with `aria-expanded`/`aria-controls` and a labelled
// region listing the same chords `keymap.ts` resolves.

import type { KeyboardEvent } from "react";
import { SHORTCUT_MAP } from "./keymap";
import { FOCUS_RING } from "./shared";
import type { MessagesModel } from "./useMessagesWorkspace";

const MAP_ID = "messages-shortcut-map";

export function ShortcutHelp({ model }: { model: MessagesModel }) {
  const { setShortcutsOpen, shortcutsOpen } = model;
  const onEscape = (event: KeyboardEvent<HTMLElement>) => {
    if (event.key !== "Escape" || !shortcutsOpen) return;
    // The map is the topmost thing this control opened: close it before
    // the global Esc order (search -> rail -> composer) runs.
    event.stopPropagation();
    setShortcutsOpen(false);
  };
  return (
    <div className="relative">
      <button
        type="button"
        aria-expanded={shortcutsOpen}
        aria-controls={MAP_ID}
        aria-label="Keyboard shortcuts"
        onClick={() => setShortcutsOpen(!shortcutsOpen)}
        onKeyDown={onEscape}
        className={`inline-flex size-8 items-center justify-center rounded-lg border border-border/70 text-xs font-bold text-muted-foreground hover:bg-muted hover:text-foreground motion-safe:transition-colors motion-reduce:transition-none [@media(pointer:coarse)]:min-h-11 [@media(pointer:coarse)]:min-w-11 ${FOCUS_RING}`}
      >
        ?
      </button>
      {shortcutsOpen && (
        <section
          id={MAP_ID}
          aria-label="Keyboard shortcuts"
          className="absolute right-0 top-full z-30 mt-1 w-80 rounded-xl border border-border/70 bg-popover p-3 text-popover-foreground elev-3 motion-safe:animate-in motion-safe:fade-in motion-safe:zoom-in-95 motion-reduce:animate-none"
        >
          <div className="mb-2 flex items-center justify-between gap-2">
            <h2 className="text-xs font-bold uppercase tracking-wide text-muted-foreground">
              Keyboard shortcuts
            </h2>
            <button
              type="button"
              onClick={() => setShortcutsOpen(false)}
              onKeyDown={onEscape}
              aria-label="Close keyboard shortcuts"
              className={`rounded-md p-1 text-muted-foreground hover:bg-muted hover:text-foreground ${FOCUS_RING}`}
            >
              ✕
            </button>
          </div>
          <dl className="space-y-1.5">
            {SHORTCUT_MAP.map((entry) => (
              <div key={entry.keys} className="flex items-baseline gap-2 text-xs">
                <dt className="shrink-0">
                  <kbd className="rounded border border-border/70 bg-muted/60 px-1.5 py-0.5 font-mono text-xs">
                    {entry.keys}
                  </kbd>
                </dt>
                <dd className="min-w-0 text-muted-foreground">{entry.label}</dd>
              </div>
            ))}
          </dl>
        </section>
      )}
    </div>
  );
}
