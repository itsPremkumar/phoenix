// ChatShellLanding.tsx — the empty-chat landing.
//
// WHAT THIS SURFACE IS FOR: it is the screen you see before the first message,
// so it has one job — say hello, offer a few ways in, and get out of the way.
// It used to also carry a paragraph naming the operator, the specialist and the
// project, a "How can I help you today?" line, and four starter cards that were
// really API probes. Together those took the whole viewport and pushed the
// transcript and composer below the fold, while the agent's name and role were
// printed two or three times in the same screen (the chat header already names
// the specialist, and the starter block named it again).
//
// The landing is now the avatar, the greeting and three starters. A starter is
// a DRAFT, not a send: it hands its prompt to `onPickStarter`, which fills the
// composer and stops there. The operator edits and sends when they mean to.
// Switching specialists lives in the chat header, where the specialist is
// already named.
"use client";

import type { LucideIcon } from "lucide-react";
import { Bug, ChevronRight, Code2, Lightbulb } from "lucide-react";
import { DEFAULT_AGENT_AVATAR, DEFAULT_AGENT_NAME } from "@/lib/default-agent";
import { landingGreeting, operatorIdentity } from "@/lib/operator";

/** One suggested opener: a short label, purpose and the draft it seeds. */
export interface LandingStarter {
  id: string;
  Icon: LucideIcon;
  label: string;
  description: string;
  prompt: string;
}

/**
 * The three suggested starters.
 *
 * They are openers, not canned runs: each prompt asks the agent to work from
 * the operator's own material rather than inventing an answer, and none of
 * them sends itself. Kept as one exported declaration so the rendered list and
 * the test that counts it cannot drift apart.
 */
export const LANDING_STARTERS: readonly LandingStarter[] = [
  {
    id: "explain",
    label: "Explain this codebase",
    prompt: "Explain the codebase structure, entry points, and module boundaries.",
    Icon: Code2,
    description: "Find the main entry points and boundaries.",
  },
  {
    id: "plan",
    label: "Plan a feature",
    prompt: "Help me plan this feature, including the approach, files, risks, and tests.",
    Icon: Lightbulb,
    description: "Turn an idea into clear next steps.",
  },
  {
    id: "debug",
    label: "Debug an issue",
    prompt: "Help me debug this issue from the symptoms and error evidence I provide.",
    Icon: Bug,
    description: "Trace a symptom from the evidence.",
  },
];

export interface ChatShellLandingProps {
  /**
   * The specialist in play, or `null` for the default agent.
   *
   * These props are still accepted because the caller passes them, but this
   * surface no longer narrates them: the chat header names the specialist and
   * the composer is the only thing an empty chat needs to offer.
   */
  botName: string | null;
  botRole?: string | null;
  botAvatar?: string | null;
  /**
   * The operator's own name, or `null` when none is configured.
   *
   * This used to default to a developer's initials, so a first-time visitor was
   * greeted by name as someone who had never used the product. The Gateway
   * authenticates requests but exposes no display name, so the honest default is
   * "no name" and the greeting degrades to a first-run line. See
   * `lib/operator.ts` for the single place a name is resolved.
   */
  userName?: string | null;
  /**
   * Whether a previous session actually exists.
   *
   * Gates the "Welcome back" phrasing, which the old build printed
   * unconditionally — a false claim on a first run. Callers derive this from
   * real history (a non-empty conversation list); it defaults to `false` so the
   * default can never overstate familiarity.
   */
  returning?: boolean;
  /**
   * Seed the composer with a starter prompt. Omit it and the starters are not
   * rendered at all: a suggestion with no way to act on it is dead copy.
   */
  onPickStarter?: (prompt: string) => void;
  /**
   * Shrink the hero once a conversation exists.
   *
   * A blank new chat is the only thing on screen, so its greeting can be
   * large. Reopening an existing (but still empty) conversation has a header,
   * a sidebar and a transcript around it - the same full-height hero reads as
   * a second welcome screen. This is a size change, never a removal.
   */
  compact?: boolean;
}

export function ChatShellLanding(props: ChatShellLandingProps) {
  const { botAvatar, userName = null, returning = false, onPickStarter, compact = false } = props;

  return (
    /* `justify-center` was the clipping cause, not `my-*`. A flex container
       taller than its scroller centres its content by overflowing *both* ends,
       and the top overflow is unreachable — the transcript scroller is
       `flex-1 overflow-y-auto`, so the greeting was sliced in half on any
       viewport where the landing block exceeded the available height. Measured:
       scroller clientH 219 vs scrollH 652.

       `my-auto` on a column flex item resolves to 0 in the cross axis (height is
       not stretched), so it centres nothing and the `py-8` already present keeps
       the spacing the design intends. `justify-start` keeps the top reachable and
       `my-auto` centres when there *is* spare room. */
    <div
      className={`@container mx-auto flex w-full max-w-4xl flex-col items-center justify-start text-center py-8 ${compact ? "space-y-3" : "space-y-6"} select-none my-auto`}
      data-shell="landing"
    >
      {/* ── Agent identity ─────────────────────────────────────────── */}
      <div className="relative group">
        <div className="absolute -inset-3 rounded-[1.75rem] bg-gradient-to-br from-agent-accent-1/25 via-agent-accent-2/15 to-agent-accent-3/20 opacity-70 blur-2xl motion-safe:transition-opacity motion-reduce:transition-none group-hover:opacity-100" />
        {/* `size-18` is NOT in Tailwind's default spacing scale (it steps
            14 -> 16 -> 20) and `tailwind.config.cjs` extends only `colors` and
            `borderRadius`, so the class generated nothing at all. The circle
            silently collapsed to its content's size while the `blur-lg` glow
            sized itself around it — the largest element on the empty state
            rendering wrong with no lint, no build error and no test. An
            arbitrary value keeps the intended 4.5rem without inventing a new
            theme scale. `lib/tailwind-class-guard.test.mjs` pins this. */}
        <div
          className={`relative ${compact ? "size-12" : "size-[4.5rem]"} rounded-2xl border border-primary/20 bg-gradient-to-br from-card via-agent-surface-panel to-primary/10 text-primary elev-2`}
        >
          {botAvatar ? (
            <span
              className={`flex size-full items-center justify-center ${compact ? "text-xl" : "text-3xl"}`}
            >
              {botAvatar}
            </span>
          ) : (
            /* No specialist picked: the default agent's own face, not a
               generic code glyph. */
            <img
              src={DEFAULT_AGENT_AVATAR}
              alt={DEFAULT_AGENT_NAME}
              className="size-full rounded-2xl object-cover"
            />
          )}
        </div>
      </div>

      {/* The greeting is the whole message. Whether it says "Welcome back" is
          decided by `landingGreeting`, which only claims a previous session when
          one is real. */}
      <h2
        className={`${compact ? "text-xl sm:text-2xl" : "text-2xl sm:text-3xl"} font-bold tracking-tight text-foreground`}
      >
        {landingGreeting(operatorIdentity(userName), returning)}
      </h2>

      {onPickStarter && (
        <fieldset
          aria-label="Suggested starters"
          className="m-0 grid w-full min-w-0 gap-3 border-0 p-0 @lg:grid-cols-2 @2xl:grid-cols-3"
        >
          <legend className="sr-only">Suggested starters</legend>
          {LANDING_STARTERS.map((starter) => (
            <button
              key={starter.id}
              type="button"
              data-starter={starter.id}
              onClick={() => onPickStarter(starter.prompt)}
              className={`group flex min-h-28 items-start gap-3 rounded-2xl border border-border/80 bg-card/75 p-4 text-left elev-1 motion-safe:transition-all motion-reduce:transition-none hover:-translate-y-0.5 hover:border-primary/30 hover:bg-card hover:elev-2 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/40 ${starter.id === "debug" ? "@lg:col-span-2 @lg:w-1/2 @lg:justify-self-center @2xl:col-span-1 @2xl:w-auto @2xl:justify-self-auto" : ""}`}
            >
              <span className="flex size-9 shrink-0 items-center justify-center rounded-xl bg-primary/8 text-primary ring-1 ring-inset ring-primary/10 motion-safe:transition-colors motion-reduce:transition-none group-hover:bg-primary/12">
                <starter.Icon className="size-4" aria-hidden="true" />
              </span>
              <span className="min-w-0 flex-1 pt-0.5">
                <span className="block min-h-8 text-xs font-semibold leading-4 text-foreground">
                  {starter.label}
                </span>
                <span className="block min-h-8 text-[11px] leading-4 text-muted-foreground">
                  {starter.description}
                </span>
              </span>
              <ChevronRight
                className="mt-1 size-3.5 shrink-0 text-muted-foreground/60 motion-safe:transition-transform motion-reduce:transition-none group-hover:translate-x-0.5 group-hover:text-primary"
                aria-hidden="true"
              />
            </button>
          ))}
        </fieldset>
      )}
    </div>
  );
}
