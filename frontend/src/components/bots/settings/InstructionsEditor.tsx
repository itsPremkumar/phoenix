"use client";

/**
 * Instructions: the bot's soul, its standing markdown instructions and the
 * personality preset.
 *
 * Preview is a local render only — it never posts and never saves. A field the
 * Gateway did not report stays absent and says not reported.
 */

import { useState } from "react";
import { Eye, PencilLine } from "lucide-react";

import { Btn } from "@/components/ui";
import { LazyMarkdownMessage } from "@/components/agent-ui/LazyMarkdownMessage";
import { type BotSettingEntry, fetchBotSetting } from "@/lib/bot-settings";
import { useAsyncRead } from "@/lib/use-async-read";

import { useSectionEditor } from "./section-editor";
import { SaveBar, SettingsCard, TextAreaField, TextField } from "./section-ui";

export function InstructionsEditor({ name }: { name: string }) {
  const { read, reload } = useAsyncRead<BotSettingEntry<"instructions">>({
    load: () => fetchBotSetting(name, "instructions"),
    deps: [name],
  });
  const editor = useSectionEditor(name, "instructions", read);
  const [preview, setPreview] = useState(false);
  const markdown = editor.draft.instructions;

  return (
    <SettingsCard
      title="Instructions"
      hint="The soul is the bot's character; the instructions are the markdown it acts on. A field the Gateway did not report says not reported; nothing is defaulted."
      read={read}
      onRetry={reload}
    >
      <TextAreaField
        label="Soul"
        hint="Short, first-person character notes."
        value={editor.draft.soul}
        placeholder="Write the bot's soul…"
        onChange={(value) => editor.setField("soul", value)}
      />

      <div className="space-y-1">
        <div className="flex items-center justify-between gap-2">
          <span className="text-xs font-semibold">Instructions (Markdown)</span>
          <Btn variant="ghost" onClick={() => setPreview((current) => !current)}>
            {preview ? (
              <>
                <PencilLine className="size-3" /> Edit
              </>
            ) : (
              <>
                <Eye className="size-3" /> Preview
              </>
            )}
          </Btn>
        </div>
        {preview ? (
          markdown === undefined ? (
            <p className="rounded-xl border border-dashed border-border/70 p-3 text-xs text-muted-foreground">
              not reported
            </p>
          ) : (
            <div className="rounded-xl border border-border/70 bg-card px-3 py-2 text-xs leading-relaxed">
              <LazyMarkdownMessage gfm={false}>
                {markdown}
              </LazyMarkdownMessage>
            </div>
          )
        ) : (
          <textarea
            className="w-full rounded-xl border border-border/70 bg-card px-3 py-2 text-xs focus:outline-none focus:ring-1 focus:ring-primary/40 text-foreground placeholder:text-muted-foreground"
            rows={8}
            value={markdown ?? ""}
            placeholder={markdown === undefined ? "not reported" : "# How this bot works…"}
            onChange={(event) => editor.setField("instructions", event.target.value)}
          />
        )}
        <p className="text-xs text-muted-foreground">
          Preview renders the draft locally; nothing is saved until Save.
        </p>
      </div>

      <TextField
        label="Personality preset"
        hint="The preset name the Gateway stores, e.g. a named tone."
        value={editor.draft.personality}
        onChange={(value) => editor.setField("personality", value)}
      />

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
