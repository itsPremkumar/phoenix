// Generated from seed/templates/project-templates.json — do not edit by hand.
// Regenerate this file when the seed templates change; never hand-edit it.
//
// Roles are intentions, not bot names: the picker maps them onto whatever bots
// the Gateway reports at runtime.

/** Shape mirrored from `seed/templates/project-templates.json`. */
export interface SeedProjectTemplate {
  id: string;
  name: string;
  summary: string;
  instructions: string;
  roles: string[];
  collaboration: {
    orchestration_mode?: string;
    moderator?: string;
    max_concurrent_speakers?: number;
    mention_policy?: string;
    auto_handoff?: boolean;
    conflict_policy?: string;
    lock_policy?: string;
    require_evidence?: boolean;
    memory_budget_chars?: number;
    transcript_digest_n?: number;
    standup_interval_turns?: number;
  };
}

/** Non-empty by generation: the seed always ships the blank template. */
export const SEED_PROJECT_TEMPLATES: [SeedProjectTemplate, ...SeedProjectTemplate[]] = [
  {
    id: "blank",
    name: "Blank project",
    summary: "A plain workspace. Add agents later.",
    instructions: "",
    roles: [],
    collaboration: {},
  },
  {
    id: "feature",
    name: "Feature build",
    summary: "Plan, implement, then review before it ships.",
    instructions:
      "Plan the change before writing code. Keep the scope to what was asked, and state any assumption you had to make.",
    roles: ["architect", "coder", "reviewer"],
    collaboration: {
      orchestration_mode: "moderated",
      require_evidence: true,
      mention_policy: "strict",
    },
  },
  {
    id: "bug-hunt",
    name: "Bug hunt",
    summary: "Reproduce, isolate the cause, then fix and prove it.",
    instructions:
      "Reproduce the failure before theorising about it. Report the exact command or input that triggers it, and confirm the fix with evidence rather than assertion.",
    roles: ["reproducer", "diagnostician", "fixer"],
    collaboration: {
      orchestration_mode: "moderated",
      lock_policy: "strict",
      require_evidence: true,
    },
  },
  {
    id: "research",
    name: "Research",
    summary: "Gather sources, compare them, and summarise the disagreement.",
    instructions:
      "Cite a source for every factual claim. Where sources disagree, say so rather than picking one silently.",
    roles: ["researcher", "fact-checker", "synthesizer"],
    collaboration: {
      orchestration_mode: "quorum",
      conflict_policy: "vote",
      require_evidence: true,
    },
  },
  {
    id: "launch",
    name: "Launch prep",
    summary: "Draft the copy, check it, and line up the rollout.",
    instructions:
      "Say plainly what is ready and what is not. A launch note that overstates readiness is worse than one that lists the gaps.",
    roles: ["writer", "editor", "release-manager"],
    collaboration: {
      orchestration_mode: "parallel",
      conflict_policy: "moderator",
      standup_interval_turns: 5,
    },
  },
];

/** The seed's blank starting point, used when a runtime override forgets one. */
export const SEED_BLANK_TEMPLATE: SeedProjectTemplate =
  SEED_PROJECT_TEMPLATES.find((template) => template.id === "blank") ?? SEED_PROJECT_TEMPLATES[0];
