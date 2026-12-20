"use client";

/**
 * Voice: enabled flag, TTS provider and wake word, plus the live runtime status.
 *
 * The status note reads /api/multimodal/capabilities and only claims an engine
 * the server marks available. The stored values stay editable because the
 * Gateway validates and stores them.
 */

import { type BotSettingEntry, fetchBotSetting } from "@/lib/bot-settings";
import { getCapabilities, type CapabilitiesReport } from "@/lib/multimodal";
import { speechOptions } from "@/lib/speech-settings";
import { useAsyncRead } from "@/lib/use-async-read";

import { useSectionEditor } from "./section-editor";
import { SaveBar, SettingsCard, TextField, TriToggle } from "./section-ui";

export function VoiceSettingsPanel({ name }: { name: string }) {
  const { read, reload } = useAsyncRead<BotSettingEntry<"voice">>({
    load: () => fetchBotSetting(name, "voice"),
    deps: [name],
  });
  const capabilities = useAsyncRead<CapabilitiesReport>({ load: getCapabilities, deps: [] });
  const speech = speechOptions(capabilities.read.state === "ok" ? capabilities.read.value : null);
  const editor = useSectionEditor(name, "voice", read);

  const runtimeStatus = (() => {
    switch (capabilities.read.state) {
      case "loading":
        return "Checking the voice runtime…";
      case "error":
        return `Voice runtime status could not be read: ${capabilities.read.reason}`;
      case "ok":
        if (speech.engine === "sherpa") return `Local speech engine is available. ${speech.detail}`;
        if (speech.engine === "http") return `A remote speech provider is configured. ${speech.detail}`;
        return `No speech engine is available. ${speech.detail}`;
    }
  })();

  return (
    <SettingsCard
      title="Voice"
      hint="Stored voice configuration. A field the Gateway did not report says not reported; no voice is assumed."
      read={read}
      onRetry={reload}
    >
      <div
        className="rounded-lg border border-agent-status-attention/40 bg-agent-status-attention/10 p-2.5 text-xs text-agent-status-attention"
        role="status"
      >
        {runtimeStatus}
        {speech.sttModels.length > 0 ? <> STT model: {speech.sttModels.join(", ")}.</> : null}
        {speech.ttsVoices.length > 0 ? <> TTS voice: {speech.ttsVoices.join(", ")}.</> : null}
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
