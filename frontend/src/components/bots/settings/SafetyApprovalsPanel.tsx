"use client";

/**
 * Per-bot Safety & Approvals.
 *
 * Two settings, both optional on the wire:
 *   - `approval_mode`: "smart" | "manual" | "off";
 *   - `guardrails`: an object of key/value pairs enforced by the Gateway.
 *
 * The rules this panel keeps:
 *   - **Nothing is defaulted.** A mode the Gateway did not report preselects
 *     none of the three options and says "not reported"; it never silently
 *     reads as "smart" or "off".
 *   - **An unknown mode survives verbatim.** A newer Gateway may add a mode
 *     this build does not know; it is displayed as sent until the operator
 *     explicitly picks one.
 *   - **Untouched guardrail values keep their original JSON type**, so a
 *     string "5" does not become the number 5 merely by being rendered.
 *   - **A rejected save shows the Gateway's reason** (`errMsg`), and the
 *     unsaved draft stays on screen.
 */

import { Plus, ShieldCheck, Trash2 } from "lucide-react";

import { Btn, inputCls } from "@/components/ui";
import {
  APPROVAL_MODE_EXPLANATIONS,
  APPROVAL_MODES,
  approvalModeLabel,
  fetchBotSafetySettings,
  type GuardrailEntry,
  isApprovalMode,
  newGuardrailRowId,
  safetyPayload,
  safetySettingsDraft,
  safetySettingsEqual,
  saveBotSafetySettings,
} from "@/lib/bot-access-settings";

import {
  renderSettingsLoadState,
  SettingsActionFooter,
  useBotSettingsDraft,
} from "./settings-panel-shared";

function duplicateKeys(entries: readonly GuardrailEntry[]): string[] {
  const seen = new Set<string>();
  const duplicates = new Set<string>();
  for (const entry of entries) {
    const key = entry.key.trim();
    if (!key) continue;
    if (seen.has(key)) duplicates.add(key);
    seen.add(key);
  }
  return [...duplicates];
}

function GuardrailInput({
  value,
  placeholder,
  label,
  disabled,
  onValueChange,
}: {
  value: string;
  placeholder: string;
  label: string;
  disabled: boolean;
  onValueChange: (value: string) => void;
}) {
  return (
    <input
      className={`${inputCls} flex-1`}
      value={value}
      onChange={(event) => onValueChange(event.currentTarget.value)}
      placeholder={placeholder}
      aria-label={label}
      disabled={disabled}
    />
  );
}

export function SafetyApprovalsPanel({ name }: { name: string }) {
  const { phase, settings, draft, saving, actionError, notice, dirty, update, reload, commit } =
    useBotSettingsDraft({
      name,
      load: fetchBotSafetySettings,
      toDraft: safetySettingsDraft,
      equal: safetySettingsEqual,
      buildPayload: safetyPayload,
      save: saveBotSafetySettings,
      isUnconfirmed: (next) => next.approval_mode === null && next.guardrails === null,
    });

  const loadState = renderSettingsLoadState(
    phase,
    "Loading safety settings…",
    "Could not load this bot's safety settings.",
    () => void reload(),
  );
  if (loadState) return loadState;
  if (!settings || !draft) return null;

  const guardrails = draft.guardrails;
  const duplicates = duplicateKeys(guardrails ?? []);
  const updateGuardrailField = (index: number, field: "key" | "text", value: string) => {
    if (guardrails === null) return;
    update({
      guardrails: guardrails.map((row, rowIndex) => {
        if (rowIndex !== index) return row;
        return field === "key" ? { ...row, key: value } : { ...row, text: value };
      }),
    });
  };

  return (
    <div className="space-y-3" data-panel="safety-approvals">
      <div className="rounded-lg border border-border/60 p-3">
        <p className="flex items-center gap-1.5 text-xs font-medium">
          <ShieldCheck className="size-3.5" /> Approval mode
        </p>
        <p className="mt-1 text-xs text-muted-foreground">
          Gateway reports:{" "}
          <span className="font-mono">{approvalModeLabel(settings.approval_mode)}</span>
        </p>
        {draft.approval_mode === null ? (
          <p className="mt-1 text-xs italic text-muted-foreground">
            No approval mode was reported, so none of the options below is preselected.
          </p>
        ) : null}
        {draft.approval_mode !== null && !isApprovalMode(draft.approval_mode) ? (
          <p className="mt-1 rounded-md border border-agent-status-attention/40 bg-agent-status-attention/5 px-2 py-1.5 text-xs text-agent-status-attention">
            The Gateway reported <span className="font-mono">{draft.approval_mode}</span>, a mode
            this build does not recognise. It is preserved verbatim unless you pick one below.
          </p>
        ) : null}
        <div role="radiogroup" aria-label="Approval mode" className="mt-2 space-y-1.5">
          {APPROVAL_MODES.map((mode) => {
            const selected = draft.approval_mode === mode;
            return (
              <label
                key={mode}
                className={`block w-full cursor-pointer rounded-lg border px-2.5 py-2 text-left transition-colors focus-within:ring-1 focus-within:ring-primary/40 ${
                  saving ? "opacity-50" : ""
                } ${
                  selected
                    ? "border-primary/60 bg-primary/10"
                    : "border-border/60 bg-muted/10 hover:bg-muted/40"
                }`}
              >
                <input
                  type="radio"
                  name="approval-mode"
                  value={mode}
                  checked={selected}
                  disabled={saving}
                  onChange={() => update({ approval_mode: mode })}
                  className="sr-only"
                />
                <span className="flex items-center gap-1.5 text-xs font-medium">
                  <span
                    className={`inline-block size-2 rounded-full ${selected ? "bg-primary" : "border border-muted-foreground/60"}`}
                    aria-hidden="true"
                  />
                  {mode}
                </span>
                <span className="mt-0.5 block pl-3.5 text-xs leading-relaxed text-muted-foreground">
                  {APPROVAL_MODE_EXPLANATIONS[mode]}
                </span>
              </label>
            );
          })}
        </div>
      </div>

      <div className="rounded-lg border border-border/60 p-3">
        <p className="text-xs font-medium">Guardrails</p>
        <p className="mt-0.5 text-xs text-muted-foreground">
          Key/value pairs enforced by the Gateway. A value is sent as JSON when it parses as JSON,
          otherwise as the literal text.
        </p>
        {guardrails === null ? (
          <p className="mt-2 text-xs italic text-muted-foreground">
            Guardrails not reported by the Gateway.
          </p>
        ) : null}
        {guardrails !== null && guardrails.length === 0 ? (
          <p className="mt-2 text-xs italic text-muted-foreground">
            The Gateway reported no guardrails.
          </p>
        ) : null}
        {duplicates.length > 0 ? (
          <p className="mt-2 rounded-md border border-agent-status-attention/40 bg-agent-status-attention/5 px-2 py-1.5 text-xs text-agent-status-attention">
            Duplicate key{duplicates.length === 1 ? "" : "s"}{" "}
            <span className="font-mono">{duplicates.join(", ")}</span> — the last row wins on save.
          </p>
        ) : null}
        <ul className="mt-2 space-y-1.5">
          {(guardrails ?? []).map((entry, index) => (
            <li key={entry.id} className="flex items-center gap-1.5">
              <GuardrailInput
                value={entry.key}
                placeholder="guardrail key"
                label={`Guardrail ${index + 1} key`}
                disabled={saving}
                onValueChange={(value) => updateGuardrailField(index, "key", value)}
              />
              <GuardrailInput
                value={entry.text}
                placeholder="value"
                label={`Guardrail ${index + 1} value`}
                disabled={saving}
                onValueChange={(value) => updateGuardrailField(index, "text", value)}
              />
              <button
                type="button"
                className="rounded-lg border border-border/60 px-1.5 py-2 text-destructive hover:bg-destructive/10 disabled:opacity-30"
                disabled={saving}
                onClick={() => {
                  if (guardrails === null) return;
                  update({ guardrails: guardrails.filter((_, i) => i !== index) });
                }}
                title="Remove guardrail"
                aria-label={`Remove guardrail ${index + 1}`}
              >
                <Trash2 className="size-3" />
              </button>
            </li>
          ))}
        </ul>
        <Btn
          variant="ghost"
          className="mt-2"
          disabled={saving}
          onClick={() =>
            update({
              guardrails: [
                ...(guardrails ?? []),
                { id: newGuardrailRowId(), key: "", original: undefined, text: "" },
              ],
            })
          }
        >
          <Plus className="size-3" /> Add guardrail
        </Btn>
      </div>

      <SettingsActionFooter
        dirty={dirty}
        saving={saving}
        saveLabel="Save safety"
        savingLabel="Saving"
        onSave={() => void commit()}
        actionError={actionError}
        notice={notice}
      />
    </div>
  );
}
