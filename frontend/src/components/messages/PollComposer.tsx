"use client";

// The New poll sheet: a real dialog with one question and a list of option
// fields (add/remove, at least two, at most POLL_MAX_OPTIONS).
//
// Validation runs before the workspace's create action, so an invalid draft
// never becomes a request; the server's rejection is kept and rendered inline
// beside the fields rather than replacing the sheet with an error page.

import { useState } from "react";
import { Plus, Trash2 } from "lucide-react";
import { Dialog } from "@/components/primitives/overlays/Dialog";
import { Btn, Field, inputCls } from "@/components/ui";
import type { RoomPoll } from "@/lib/comm";
import { errMsg } from "@/lib/http";
import {
  POLL_MAX_OPTIONS,
  POLL_MIN_OPTIONS,
  submitPollDraft,
} from "./poll-card";

/** Option field placeholders, A through J (the maximum), then the number. */
const OPTION_LETTERS = "ABCDEFGHIJ";

/**
 * One option row: `id` is React mount identity, minted at creation and never
 * derived from the text, so editing does not remount the input and removing a
 * row does not hand its DOM to the next one.
 */
interface OptionRow {
  id: string;
  text: string;
}

let nextOptionId = 1;

const optionRow = (text: string): OptionRow => ({ id: `option-${nextOptionId++}`, text });

const blankOptions = (): OptionRow[] => [optionRow(""), optionRow("")];

export function PollComposer(props: {
  open: boolean;
  onClose: () => void;
  /** The workspace's create action; it rejects with the server's reason. */
  onCreate: (question: string, options: string[]) => Promise<RoomPoll>;
}) {
  const [question, setQuestion] = useState("");
  const [options, setOptions] = useState<OptionRow[]>(blankOptions);
  const [validation, setValidation] = useState<string | null>(null);
  const [serverError, setServerError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);

  const reset = () => {
    setQuestion("");
    setOptions(blankOptions());
    setValidation(null);
    setServerError(null);
  };

  const close = () => {
    if (submitting) return;
    reset();
    props.onClose();
  };

  const submit = async () => {
    if (submitting) return;
    setValidation(null);
    setServerError(null);
    setSubmitting(true);
    try {
      const result = await submitPollDraft(question, options.map((row) => row.text), props.onCreate);
      if (!result.ok) {
        setValidation(result.reason);
        return;
      }
      reset();
      props.onClose();
    } catch (e) {
      setServerError(errMsg(e));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <Dialog
      open={props.open}
      onClose={close}
      title="New poll"
      description="Ask the room one question with two or more options."
      size="md"
      footer={
        <>
          <Btn variant="ghost" onClick={close} disabled={submitting}>
            Cancel
          </Btn>
          <Btn onClick={() => void submit()} disabled={submitting}>
            {submitting ? "Creating…" : "Create poll"}
          </Btn>
        </>
      }
    >
      <div className="space-y-3">
        <Field label="Question">
          <input
            value={question}
            onChange={(e) => setQuestion(e.target.value)}
            placeholder="Ask the room…"
            aria-label="Poll question"
            className={inputCls}
          />
        </Field>

        <div className="space-y-2">
          <p className="text-xs font-semibold">Options</p>
          {options.map((option, index) => (
            <div key={option.id} className="flex items-center gap-2">
              <input
                value={option.text}
                onChange={(e) =>
                  setOptions((prev) =>
                    prev.map((row, i) => (i === index ? { ...row, text: e.target.value } : row)),
                  )
                }
                placeholder={`Option ${OPTION_LETTERS[index] ?? index + 1}`}
                aria-label={`Option ${index + 1}`}
                className={inputCls}
              />
              <Btn
                variant="ghost"
                ariaLabel={`Remove option ${index + 1}`}
                disabled={submitting || options.length <= POLL_MIN_OPTIONS}
                onClick={() =>
                  setOptions((prev) => prev.filter((_, i) => i !== index))
                }
              >
                <Trash2 className="size-3.5" aria-hidden="true" />
              </Btn>
            </div>
          ))}
          <Btn
            variant="ghost"
            disabled={submitting || options.length >= POLL_MAX_OPTIONS}
            onClick={() => setOptions((prev) => [...prev, optionRow("")])}
          >
            <Plus className="size-3.5" aria-hidden="true" /> Add option
          </Btn>
          <p className="text-xs text-muted-foreground">
            At least two options. Example: Option A, Option B, Option C.
          </p>
        </div>

        {validation && (
          <p role="alert" className="text-xs text-destructive">
            {validation}
          </p>
        )}
        {serverError && (
          <p role="alert" className="text-xs text-destructive">
            {serverError}
          </p>
        )}
      </div>
    </Dialog>
  );
}
