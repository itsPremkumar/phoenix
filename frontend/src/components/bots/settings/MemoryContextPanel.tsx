"use client";

/**
 * Memory & context: the memory provider, the context files the bot loads and
 * the section's enabled flag.
 *
 * The file list is add/remove only. Rows come from the server or from what the
 * operator typed into the add box (trimmed, never blank), so saving can never
 * write an empty path. An unreported list is distinguished from a reported
 * empty one.
 */

import { useState } from "react";
import { Plus, Trash2 } from "lucide-react";

import { Btn, Field, inputCls } from "@/components/ui";
import { type BotSettingEntry, fetchBotSetting } from "@/lib/bot-settings";
import { useAsyncRead } from "@/lib/use-async-read";

import { useSectionEditor } from "./section-editor";
import { SaveBar, SettingsCard, TextField, TriToggle } from "./section-ui";

export function MemoryContextPanel({ name }: { name: string }) {
  const { read, reload } = useAsyncRead<BotSettingEntry<"memory">>({
    load: () => fetchBotSetting(name, "memory"),
    deps: [name],
  });
  const editor = useSectionEditor(name, "memory", read);
  const [newFile, setNewFile] = useState("");

  const files = editor.draft.context_files ?? [];
  const filesReported = editor.entry?.value.context_files !== undefined;

  const addFile = () => {
    const file = newFile.trim();
    if (!file) return;
    editor.setField("context_files", [...files, file]);
    setNewFile("");
  };

  return (
    <SettingsCard
      title="Memory & Context"
      hint="Where the bot remembers from and which files it loads. Anything the Gateway did not report says not reported; no provider is assumed."
      read={read}
      onRetry={reload}
    >
      <div className="grid gap-3 sm:grid-cols-2">
        <TriToggle
          label="Enabled"
          hint="Whether this bot uses the memory pipeline."
          value={editor.draft.enabled}
          onChange={(value) => editor.setField("enabled", value)}
        />
        <TextField
          label="Memory provider"
          hint="The provider name the Gateway stores."
          value={editor.draft.provider}
          onChange={(value) => editor.setField("provider", value)}
        />
      </div>

      <Field label="Context files" hint="Paths loaded into the bot's context, in order.">
        <div className="space-y-1.5">
          {!filesReported && files.length === 0 ? (
            <p className="text-xs text-muted-foreground">not reported</p>
          ) : files.length === 0 ? (
            <p className="text-xs text-muted-foreground">
              The Gateway reported an empty list.
            </p>
          ) : (
            <ul className="space-y-1">
              {files.map((file, index) => (
                <li
                  key={`${file}-${index}`}
                  className="flex items-center gap-2 rounded-lg border border-border/60 px-2 py-1.5 text-xs"
                >
                  <span className="min-w-0 flex-1 truncate font-mono">{file}</span>
                  <button
                    type="button"
                    className="rounded-lg border border-border/60 p-1 text-destructive hover:bg-destructive/10"
                    title="Remove this context file"
                    aria-label={`Remove ${file}`}
                    onClick={() =>
                      editor.setField(
                        "context_files",
                        files.filter((_, fileIndex) => fileIndex !== index),
                      )
                    }
                  >
                    <Trash2 className="size-3" />
                  </button>
                </li>
              ))}
            </ul>
          )}

          <div className="flex items-center gap-1.5">
            <input
              className={inputCls}
              value={newFile}
              placeholder="path/to/context-file.md"
              onChange={(event) => setNewFile(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === "Enter") {
                  event.preventDefault();
                  addFile();
                }
              }}
            />
            <Btn variant="ghost" disabled={!newFile.trim()} onClick={addFile}>
              <Plus className="size-3" /> Add
            </Btn>
          </div>
        </div>
      </Field>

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
