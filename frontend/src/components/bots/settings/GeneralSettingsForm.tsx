"use client";

/**
 * General settings: who the bot is and where it sits.
 *
 * Every control is bound to `editor.draft`, which starts as the server's
 * value. A field the Gateway did not send renders empty with a "not reported"
 * placeholder — never a default this build chose.
 */

import { BotSettingEntry, fetchBotSetting } from "@/lib/bot-settings";
import { useAsyncRead } from "@/lib/use-async-read";

import { useSectionEditor } from "./section-editor";
import { SaveBar, SettingsCard, TextField } from "./section-ui";

export function GeneralSettingsForm({ name }: { name: string }) {
  const { read, reload } = useAsyncRead<BotSettingEntry<"general">>({
    load: () => fetchBotSetting(name, "general"),
    deps: [name],
  });
  const editor = useSectionEditor(name, "general", read);

  return (
    <SettingsCard
      title="General"
      hint="Identity, org placement, liveness and avatar. Anything the Gateway did not report says not reported; no default is filled in."
      read={read}
      onRetry={reload}
    >
      <div className="grid gap-3 sm:grid-cols-2">
        <TextField
          label="Display name"
          value={editor.draft.display_name}
          onChange={(value) => editor.setField("display_name", value)}
        />
        <TextField
          label="Role"
          value={editor.draft.role}
          onChange={(value) => editor.setField("role", value)}
        />
        <TextField
          label="Department"
          value={editor.draft.department}
          onChange={(value) => editor.setField("department", value)}
        />
        <TextField
          label="Reports to"
          value={editor.draft.reports_to}
          onChange={(value) => editor.setField("reports_to", value)}
        />
        <TextField
          label="Heartbeat"
          hint="The liveness cadence the bot reports."
          value={editor.draft.heartbeat}
          onChange={(value) => editor.setField("heartbeat", value)}
        />
        <TextField
          label="Succession fallback"
          hint="Who takes over if this bot is lost."
          value={editor.draft.succession_fallback}
          onChange={(value) => editor.setField("succession_fallback", value)}
        />
        <TextField
          label="Avatar"
          hint="A short glyph or emoji."
          value={editor.draft.avatar}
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
