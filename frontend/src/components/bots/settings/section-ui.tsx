/**
 * Small shared controls for the bot-settings forms.
 *
 * The one rule they all encode: an absent server value is shown as
 * "not reported" (or as a third select option), never as the control's
 * resting default. A checkbox would silently paint "off" for a field the
 * Gateway never sent, so booleans use a tri-state select instead.
 */

"use client";

import { AlertTriangle, Check, RefreshCw } from "lucide-react";
import type { ChangeEvent, ReactNode } from "react";
import { useState } from "react";

import { Btn, Field, inputCls } from "@/components/ui";
import type { BotSettingSection } from "@/lib/bot-settings";
import type { AsyncRead } from "@/lib/use-async-read";
import { type SectionEditor, useBotSettingSection } from "./section-editor";

/** The section card: title, hint, and the loading/error/ok gate. */
export function SettingsCard<T>(props: {
  title: string;
  hint?: string;
  read: AsyncRead<T>;
  onRetry: () => void;
  children: ReactNode;
}) {
  return (
    <section className="rounded-xl border border-border/60 bg-card/40 p-4 space-y-4">
      <div>
        <h3 className="text-sm font-semibold">{props.title}</h3>
        {props.hint && <p className="mt-0.5 text-xs text-muted-foreground">{props.hint}</p>}
      </div>

      {props.read.state === "loading" && (
        <output className="block text-sm text-muted-foreground">Loading this section…</output>
      )}

      {props.read.state === "error" && (
        <div
          className="rounded-lg border border-destructive/40 bg-destructive/5 p-3 text-xs text-destructive"
          role="alert"
        >
          <p className="flex items-start gap-2">
            <AlertTriangle className="mt-0.5 size-3.5 shrink-0" />
            <span>
              Could not load this section. The gateway said:{" "}
              <span className="font-mono">{props.read.reason}</span>
            </span>
          </p>
          <Btn variant="ghost" className="mt-2" onClick={props.onRetry}>
            <RefreshCw className="size-3" /> Retry
          </Btn>
        </div>
      )}

      {props.read.state === "ok" && props.children}
    </section>
  );
}

type TextSettingFieldProps = {
  label: string;
  hint?: string;
  value: string | undefined;
  placeholder?: string;
  onChange: (value: string) => void;
};

function textPlaceholder(
  value: string | undefined,
  placeholder: string | undefined,
  emptyPlaceholder = "not reported",
): string | undefined {
  return value === undefined ? emptyPlaceholder : placeholder;
}

function textControlProps(props: TextSettingFieldProps & { emptyPlaceholder?: string }) {
  return {
    value: props.value ?? "",
    placeholder: textPlaceholder(props.value, props.placeholder, props.emptyPlaceholder),
    onChange: (event: ChangeEvent<HTMLInputElement | HTMLTextAreaElement>) =>
      props.onChange(event.target.value),
  };
}

export function TextField(props: TextSettingFieldProps & { emptyPlaceholder?: string }) {
  return (
    <Field label={props.label} hint={props.hint}>
      <input className={inputCls} {...textControlProps(props)} />
    </Field>
  );
}

export function TextAreaField(props: TextSettingFieldProps & { rows?: number }) {
  return (
    <Field label={props.label} hint={props.hint}>
      <textarea
        className={`${inputCls} min-h-24 resize-y`}
        rows={props.rows ?? 5}
        {...textControlProps(props)}
      />
    </Field>
  );
}

/**
 * A boolean with a third "not reported" state.
 *
 * `value === undefined` is not `false`: the Gateway may simply not have sent
 * the field, and a checkbox cannot say that.
 *
 * The absent option is shown but disabled. The settings PUT carries the
 * changed-fields object and `changedSettingFields` drops an undefined value, so
 * choosing "not reported" would send nothing and the stored value would come
 * back on reload. The server stores the whole section object, so a null field
 * would also erase every sibling field - there is no safe per-field clear on
 * this wire, and the control must not pretend there is one.
 */
export function TriToggle(props: {
  label: string;
  hint?: string;
  value: boolean | undefined;
  onChange: (value: boolean | undefined) => void;
}) {
  return (
    <Field label={props.label} hint={props.hint}>
      <select
        className={inputCls}
        value={props.value === undefined ? "" : props.value ? "on" : "off"}
        onChange={(event) =>
          props.onChange(event.target.value === "" ? undefined : event.target.value === "on")
        }
      >
        <option value="" disabled>
          not reported
        </option>
        <option value="on">On</option>
        <option value="off">Off</option>
      </select>
    </Field>
  );
}

/**
 * A decimal input.
 *
 * The text is local so an intermediate "0." survives a keystroke; the parent
 * only ever receives a finite number (or `undefined` when cleared). External
 * resets (save/reload) sync the text when it no longer parses to the value.
 */
export function NumberField(props: {
  label: string;
  hint?: string;
  value: number | undefined;
  onChange: (value: number | undefined) => void;
}) {
  const [text, setText] = useState(props.value === undefined ? "" : String(props.value));

  // The field mirrors the prop but lets the operator hold an intermediate
  // draft ("1."), so the reconcile runs during render when the prop changes -
  // the documented adjust-state pattern - instead of in an effect.
  const [lastValue, setLastValue] = useState(props.value);
  if (lastValue !== props.value) {
    setLastValue(props.value);
    const parsed = text.trim() === "" ? undefined : Number(text);
    if (parsed !== props.value) {
      setText(props.value === undefined ? "" : String(props.value));
    }
  }

  return (
    <Field label={props.label} hint={props.hint}>
      <input
        className={inputCls}
        inputMode="decimal"
        value={text}
        placeholder={props.value === undefined && text === "" ? "not reported" : undefined}
        onChange={(event) => {
          const next = event.target.value;
          setText(next);
          if (next.trim() === "") {
            props.onChange(undefined);
            return;
          }
          const parsed = Number(next);
          if (Number.isFinite(parsed)) props.onChange(parsed);
        }}
      />
    </Field>
  );
}

/** The save row: gated on a real diff, and never silent about a refusal. */
export function SaveBar(props: {
  dirty: boolean;
  saving: boolean;
  saved: boolean;
  error: string | null;
  onSave: () => void;
}) {
  return (
    <div className="space-y-2 border-t border-border/60 pt-3">
      <div className="flex flex-wrap items-center gap-2">
        <Btn
          onClick={props.onSave}
          disabled={!props.dirty || props.saving}
          title={props.dirty ? undefined : "No changes to save."}
        >
          {props.saving ? (
            "Saving…"
          ) : (
            <>
              <Check className="size-3" /> Save
            </>
          )}
        </Btn>
        <span className="text-xs text-muted-foreground">
          {props.dirty
            ? "Only the fields you changed are sent."
            : props.saved
              ? "Saved."
              : "In sync with the Gateway."}
        </span>
      </div>
      {props.error && (
        <p
          className="rounded-lg border border-destructive/40 bg-destructive/5 p-2 text-xs text-destructive"
          role="alert"
        >
          The save was refused: <span className="font-mono">{props.error}</span>
        </p>
      )}
    </div>
  );
}

/** SaveBar wired to a section editor's state. */
export function EditorSaveBar<S extends BotSettingSection>({
  editor,
}: {
  editor: SectionEditor<S>;
}) {
  return (
    <SaveBar
      dirty={editor.dirty}
      saving={editor.saving}
      saved={editor.saved}
      error={editor.saveError}
      onSave={() => void editor.save()}
    />
  );
}

/** Standard section panel: load/read gate + card + save bar. */
export function SectionSettingsPanel<S extends BotSettingSection>(props: {
  name: string;
  section: S;
  title: string;
  hint?: string;
  children: (editor: SectionEditor<S>) => ReactNode;
}) {
  const { read, reload, editor } = useBotSettingSection(props.name, props.section);
  return (
    <SettingsCard
      title={props.title}
      {...(props.hint !== undefined ? { hint: props.hint } : {})}
      read={read}
      onRetry={reload}
    >
      {props.children(editor)}
      <EditorSaveBar editor={editor} />
    </SettingsCard>
  );
}
