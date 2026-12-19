"use client";

/**
 * General settings: who the bot is and where it sits.
 *
 * Every control is bound to `editor.draft`, which starts as the server's
 * value. A field the settings store did not send falls back to what the bot
 * profile already reports - the same identity the page header shows - so a
 * value the page knows is never painted as blank. When that is unknown too the
 * field says "not set" and points at itself as the place to set it, never a
 * default this build chose.
 */

import { type BotSettingEntry, fetchBotSetting } from "@/lib/bot-settings";
import { useAsyncRead } from "@/lib/use-async-read";
import type { BotProfile } from "@/types/bots";

import { useSectionEditor } from "./section-editor";
import { SaveBar, SettingsCard, TextField } from "./section-ui";

/**
 * One general-settings text control.
 *
 * The stored section wins. When it did not report the field, the bot profile
 * is the honest fallback; `profileKnown` separates "the profile answered and
 * the field is empty" (`not set`) from "the profile read failed" (unknown,
 * which must not claim nothing is set).
 */
function GeneralTextField(props: {
  label: string;
  baseHint?: string;
  stored: string | undefined;
  known: string | null | undefined;
  profileKnown: boolean;
  onChange: (value: string) => void;
}) {
  const value = props.stored ?? (props.known ? props.known : undefined);
  const sourceHint =
    props.stored !== undefined
      ? undefined
      : props.known
        ? "From the bot profile. Saving stores it in this section."
        : props.profileKnown
          ? "Not set. Use this field to set it."
          : "The bot profile could not be read, so this value is unknown.";
  const hint = [props.baseHint, sourceHint].filter(Boolean).join(" ");

  return (
    <TextField
      label={props.label}
      {...(hint ? { hint } : {})}
      value={value}
      emptyPlaceholder={props.profileKnown ? "not set" : "not reported"}
      onChange={props.onChange}
    />
  );
}

export function GeneralSettingsForm({
  name,
  profile,
  profileKnown = false,
}: {
  name: string;
  profile?: BotProfile | null;
  profileKnown?: boolean;
}) {
  const { read, reload } = useAsyncRead<BotSettingEntry<"general">>({
    load: () => fetchBotSetting(name, "general"),
    deps: [name],
  });
  const editor = useSectionEditor(name, "general", read);

  return (
    <SettingsCard
      title="General"
      hint="Identity, org placement, liveness and avatar. The bot profile fills anything this section has not stored; nothing is defaulted."
      read={read}
      onRetry={reload}
    >
      <div className="grid gap-3 sm:grid-cols-2">
        <GeneralTextField
          label="Display name"
          stored={editor.draft.display_name}
          known={profile?.display_name}
          profileKnown={profileKnown}
          onChange={(value) => editor.setField("display_name", value)}
        />
        <GeneralTextField
          label="Role"
          stored={editor.draft.role}
          known={profile?.role}
          profileKnown={profileKnown}
          onChange={(value) => editor.setField("role", value)}
        />
        <GeneralTextField
          label="Department"
          stored={editor.draft.department}
          known={profile?.department}
          profileKnown={profileKnown}
          onChange={(value) => editor.setField("department", value)}
        />
        <GeneralTextField
          label="Reports to"
          stored={editor.draft.reports_to}
          known={profile?.reports_to}
          profileKnown={profileKnown}
          onChange={(value) => editor.setField("reports_to", value)}
        />
        <GeneralTextField
          label="Heartbeat"
          baseHint="The liveness cadence the bot reports."
          stored={editor.draft.heartbeat}
          known={profile?.heartbeat}
          profileKnown={profileKnown}
          onChange={(value) => editor.setField("heartbeat", value)}
        />
        <GeneralTextField
          label="Succession fallback"
          baseHint="Who takes over if this bot is lost."
          stored={editor.draft.succession_fallback}
          known={profile?.succession_fallback}
          profileKnown={profileKnown}
          onChange={(value) => editor.setField("succession_fallback", value)}
        />
        <GeneralTextField
          label="Avatar"
          baseHint="A short glyph or emoji."
          stored={editor.draft.avatar}
          known={profile?.avatar}
          profileKnown={profileKnown}
          onChange={(value) => editor.setField("avatar", value)}
        />
      </div>

      <SaveBar
        dirty={editor.dirty}
        saving={editor.saving}
        saved={editor.saved}
        error={editor.saveError}
        onSave={() => void editor.save()}
      />
    </SettingsCard>
  );
}
