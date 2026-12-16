"use client";

/**
 * The keyboard shortcut legend, opened with `?`.
 *
 * The list itself lives in `lib/chat-experience.ts`, next to the handlers that
 * honour the same chords, so a shortcut cannot quietly stop working while the
 * legend keeps advertising it.
 */

import { Dialog } from "@/components/primitives/overlays/Dialog";
import { CHAT_SHORTCUTS } from "@/lib/chat-experience";

export interface ShortcutLegendProps {
  open: boolean;
  onClose: () => void;
}

export function ShortcutLegend({ open, onClose }: ShortcutLegendProps) {
  return (
    <Dialog
      open={open}
      onClose={onClose}
      title="Keyboard shortcuts"
      description="Every chord the chat surface honours."
      size="md"
    >
      <dl className="grid grid-cols-1 gap-x-6 gap-y-2 sm:grid-cols-2">
        {CHAT_SHORTCUTS.map((entry) => (
          <div
            key={entry.keys}
            className="flex items-baseline justify-between gap-3 border-b border-agent-line-subtle/60 pb-1.5"
          >
            <dt className="text-xs text-agent-ink-secondary">{entry.action}</dt>
            <dd className="shrink-0">
              <kbd className="rounded-md border border-agent-line-subtle bg-agent-surface-raised px-1.5 py-0.5 font-mono text-[11px] text-agent-ink-primary">
                {entry.keys}
              </kbd>
            </dd>
          </div>
        ))}
      </dl>
    </Dialog>
  );
}

export default ShortcutLegend;
