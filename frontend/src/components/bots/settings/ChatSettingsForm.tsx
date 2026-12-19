"use client";

/**
 * Chat behavior: reasoning effort, streaming, tool-call display and sampling.
 *
 * No option list is invented here. Reasoning effort and tool-call display are
 * free text because the Gateway has not published an enumeration to this
 * build; a select of made-up choices would be a lie about what it accepts.
 */

import { type BotSettingEntry, fetchBotSetting } from "@/lib/bot-settings";
import { useAsyncRead } from "@/lib/use-async-read";

import { useSectionEditor } from "./section-editor";
import { NumberField, SaveBar, SettingsCard, TextField, TriToggle } from "./section-ui";

export function ChatSettingsForm({ name }: { name: string }) {
  const { read, reload } = useAsyncRead<BotSettingEntry<"chat">>({
    load: () => fetchBotSetting(name, "chat"),
    deps: [name],
  });
  const editor = useSectionEditor(name, "chat", read);

  return (
    <SettingsCard
      title="Chat"
      hint="How the bot reasons and answers. A field the Gateway did not report says not reported; no default is assumed."
      read={read}
      onRetry={reload}
    >
      <div className="grid gap-3 sm:grid-cols-2">
        <TextField
          label="Reasoning effort"
          hint="The effort level the Gateway stores for this bot."
          value={editor.draft.reasoning_effort}
          onChange={(value) => editor.setField("reasoning_effort", value)}
        />
        <TriToggle
          label="Streaming"
          hint="Stream tokens as they are produced."
          value={editor.draft.streaming}
          onChange={(value) => editor.setField("streaming", value)}
        />
        <TextField
          label="Tool-call display"
          hint="How tool calls are shown in the transcript."
          value={editor.draft.tool_call_display}
          onChange={(value) => editor.setField("tool_call_display", value)}
        />
        <NumberField
          label="Temperature"
          hint="Sampling temperature; the Gateway validates the range."
          value={editor.draft.temperature}
          onChange={(value) => editor.setField("temperature", value)}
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
