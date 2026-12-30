"use client";

/**
 * BotSettingsPanel — the per-bot settings shell.
 *
 * Left nav groups the five core sections this build renders (General,
 * Instructions, Chat, Memory & Context, Voice). The remaining contract
 * sections (Tools, Plugins, Providers & Keys, Safety & Approvals) appear only
 * when the host registers a component for them: an unregistered slot is
 * absent, never a dead tab that opens an empty page. A plain `children` block
 * is accepted as one more registered entry under "Extensions".
 *
 * The shell also reads the GET-all index so it can say which sections the
 * Gateway actually reported. That read never gates the forms: each panel reads
 * its own section through `useAsyncRead`, so an index failure cannot blank the
 * editor.
 */

import type { ReactNode } from "react";
import { useState } from "react";

import { type BotSettingSection, fetchBotSettings } from "@/lib/bot-settings";
import { useAsyncRead } from "@/lib/use-async-read";
import type { BotProfile } from "@/types/bots";

import { ChatSettingsForm } from "./ChatSettingsForm";
import { GeneralSettingsForm } from "./GeneralSettingsForm";
import { InstructionsEditor } from "./InstructionsEditor";
import { MemoryContextPanel } from "./MemoryContextPanel";
import { VoiceSettingsPanel } from "./VoiceSettingsPanel";

/** Slots the host may register a component for. */
type BotSettingsSlot = "tools" | "plugins" | "providers" | "safety";

type SettingsSectionId = BotSettingSection | "extensions";

const NAV_GROUPS: ReadonlyArray<{
  label: string;
  sections: ReadonlyArray<{ id: BotSettingSection; label: string }>;
}> = [
  {
    label: "Agent",
    sections: [
      { id: "general", label: "General" },
      { id: "instructions", label: "Instructions" },
    ],
  },
  {
    label: "Behavior",
    sections: [
      { id: "chat", label: "Chat" },
      { id: "memory", label: "Memory & Context" },
      { id: "voice", label: "Voice" },
    ],
  },
];

const SLOT_SECTIONS: ReadonlyArray<{ id: BotSettingsSlot; label: string }> = [
  { id: "tools", label: "Tools" },
  { id: "plugins", label: "Plugins" },
  { id: "providers", label: "Providers & Keys" },
  { id: "safety", label: "Safety & Approvals" },
];

export interface BotSettingsPanelProps {
  name: string;
  /**
   * Registered section components keyed by slot. A slot without a component
   * is not rendered in the nav at all.
   */
  registered?: Partial<Record<BotSettingsSlot, ReactNode>>;
  /** One more registered block, rendered under an "Extensions" entry. */
  children?: ReactNode;
  /**
   * The bot profile the page already read. The General form uses it as the
   * known fallback for fields the settings store has not reported, so the
   * same identity the header shows is never painted as blank here.
   */
  profile?: BotProfile | null;
  /** Whether the profile read actually answered (separates "empty" from "unknown"). */
  profileKnown?: boolean;
}

function NavButton(props: {
  label: string;
  active: boolean;
  unreported: boolean;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      onClick={props.onClick}
      aria-current={props.active ? "page" : undefined}
      title={
        props.unreported
          ? "Nothing is stored for this section yet. Open it to set values."
          : undefined
      }
      className={`flex w-full items-center justify-between gap-2 rounded-lg px-2.5 py-1.5 text-left text-xs ${
        props.active
          ? "bg-primary/10 font-semibold text-primary"
          : "text-muted-foreground hover:bg-muted/40"
      }`}
    >
      <span>{props.label}</span>
      {props.unreported && (
        <span className="shrink-0 text-xs font-normal text-muted-foreground">not set</span>
      )}
    </button>
  );
}

function NavGroup(props: {
  label: string;
  items: ReadonlyArray<{ id: SettingsSectionId; label: string }>;
  active: SettingsSectionId;
  isUnreported: (id: SettingsSectionId) => boolean;
  onSelect: (id: SettingsSectionId) => void;
}) {
  return (
    <div>
      <p className="mb-1 px-2.5 text-xs font-semibold uppercase tracking-wide text-muted-foreground">
        {props.label}
      </p>
      <div className="space-y-0.5">
        {props.items.map((item) => (
          <NavButton
            key={item.id}
            label={item.label}
            active={props.active === item.id}
            unreported={props.isUnreported(item.id)}
            onClick={() => props.onSelect(item.id)}
          />
        ))}
      </div>
    </div>
  );
}

export function BotSettingsPanel({
  name,
  registered,
  children,
  profile,
  profileKnown,
}: BotSettingsPanelProps) {
  const [requested, setRequested] = useState<SettingsSectionId>("general");

  const overview = useAsyncRead({
    load: () => fetchBotSettings(name),
    deps: [name],
  });
  const reported =
    overview.read.state === "ok"
      ? new Set<BotSettingSection>(overview.read.value.reportedSections)
      : null;

  const extraEntries: Array<{ id: SettingsSectionId; label: string }> = [
    ...SLOT_SECTIONS.filter((slot) => registered?.[slot.id] !== undefined),
    ...(children ? [{ id: "extensions" as const, label: "Extensions" }] : []),
  ];
  const available = new Set<SettingsSectionId>([
    ...NAV_GROUPS.flatMap((group) => group.sections.map((section) => section.id)),
    ...extraEntries.map((entry) => entry.id),
  ]);
  const active: SettingsSectionId = available.has(requested) ? requested : "general";

  const content: Record<SettingsSectionId, ReactNode> = {
    general: (
      <GeneralSettingsForm
        name={name}
        profile={profile ?? null}
        profileKnown={profileKnown ?? false}
      />
    ),
    instructions: <InstructionsEditor name={name} />,
    chat: <ChatSettingsForm name={name} />,
    memory: <MemoryContextPanel name={name} />,
    voice: <VoiceSettingsPanel name={name} />,
    tools: registered?.tools ?? null,
    plugins: registered?.plugins ?? null,
    providers: registered?.providers ?? null,
    safety: registered?.safety ?? null,
    extensions: children ?? null,
  };

  const isUnreported = (id: SettingsSectionId): boolean =>
    reported !== null && id !== "extensions" && !reported.has(id);

  return (
    <section className="rounded-xl border border-border/60 bg-card/40">
      <header className="border-b border-border/60 p-4">
        <h2 className="text-xs font-semibold uppercase tracking-wide text-muted-foreground">
          Bot settings
        </h2>
        <p className="mt-0.5 text-sm font-medium">{name}</p>
        {overview.read.state === "error" && (
          <output className="mt-1 block text-xs text-muted-foreground">
            {/* A route this runtime does not implement is a state, not a
                failure: say so once, neutrally, instead of echoing it as an
                error from every panel that reads the index. */}
            {/not implemented|does not serve this route/i.test(overview.read.reason) ? (
              "This runtime does not implement per-bot settings yet."
            ) : (
              <>
                The settings list could not be read:{" "}
                <span className="font-mono">{overview.read.reason}</span>.
              </>
            )}{" "}
            Each panel below still loads its own settings.
          </output>
        )}
        {/* Nothing stored is the normal first-run state: the nav's "not set"
            markers already say it, so there is no jargon line to print. */}
        {overview.read.state === "ok" && overview.read.value.reportedSections.length > 0 && (
          <p className="mt-1 text-xs text-muted-foreground">
            Stored sections reported: {overview.read.value.reportedSections.join(", ")}.
          </p>
        )}
      </header>

      <div className="grid gap-4 p-4 md:grid-cols-[220px_minmax(0,1fr)]">
        <nav aria-label="Bot settings sections" className="space-y-4">
          {NAV_GROUPS.map((group) => (
            <NavGroup
              key={group.label}
              label={group.label}
              items={group.sections}
              active={active}
              isUnreported={isUnreported}
              onSelect={setRequested}
            />
          ))}

          {extraEntries.length > 0 && (
            <NavGroup
              label="Capabilities"
              items={extraEntries}
              active={active}
              isUnreported={isUnreported}
              onSelect={setRequested}
            />
          )}
        </nav>

        <div className="min-w-0">{content[active]}</div>
      </div>
    </section>
  );
}
