"use client";

/**
 * Voice: enabled flag, TTS provider and wake word.
 *
 * The runtime does not exist in this build, and the panel says so instead of
 * offering a microphone or a preview button that would pretend to work. The
 * values are still editable because the Gateway validates and stores them.
 */

import { type BotSettingEntry, fetchBotSetting } from "@/lib/bot-settings";
import { useAsyncRead } from "@/lib/use-async-read";

import { useSectionEditor } from "./section-editor";
import { SaveBar, SettingsCard, TextField, TriToggle } from "./section-ui";

export function VoiceSettingsPanel({ name }: { name: string }) {
  const { read, reload } = useAsyncRead<BotSettingEntry<"voice">>({
    load: () => fetchBotSetting(name, "voice"),
    deps: [name],
  });
  const editor = useSectionEditor(name, "voice", read);

  return (
    <SettingsCard
      title="Voice"
      hint="Stored voice configuration. A field the Gateway did not report says not reported; no voice is assumed."
      read={read}
      onRetry={reload}
    >
      <div
        className="rounded-lg border border-agent-status-attention/40 bg-agent-status-attention/10 p-2.5 text-xs text-agent-status-attention"
        role="note"
      >
        <span className="font-semibold">Voice runtime is not yet available in this build.</span>{" "}
        These values are stored and validated by the Gateway, but no speech is captured or played
        here — there is no microphone, no wake listener and no TTS playback to test.
      </div>

      <div className="grid gap-3 sm:grid-cols-2">
        <TriToggle
          label="Enabled"
          hint="Whether voice is enabled for this bot."
          value={editor.draft.enabled}
          onChange={(value) => editor.setField("enabled", value)}
        />
        <TextField
          label="TTS provider"
          hint="The text-to-speech provider name."
          value={editor.draft.tts_provider}
          onChange={(value) => editor.setField("tts_provider", value)}
        />
        <TextField
          label="Wake word"
          hint="The phrase that would wake the bot once the runtime exists."
          value={editor.draft.wake_word}
          onChange={(value) => editor.setField("wake_word", value)}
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
