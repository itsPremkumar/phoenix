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

import { useCallback, useEffect, useRef, useState } from "react";
import { AlertTriangle, Loader2, Plus, Save, ShieldCheck, Trash2 } from "lucide-react";

import { Btn, inputCls } from "@/components/ui";
import {
  APPROVAL_MODES,
  APPROVAL_MODE_EXPLANATIONS,
  approvalModeLabel,
  fetchBotSafetySettings,
  isApprovalMode,
  newGuardrailRowId,
  safetyPayload,
  safetySettingsDraft,
  safetySettingsEqual,
  saveBotSafetySettings,
  type GuardrailEntry,
  type SafetySettings,
  type SafetySettingsDraft,
} from "@/lib/bot-access-settings";
import { errMsg } from "@/lib/http";
import { type AsyncRead, settleRead } from "@/lib/use-async-read";

type Phase = { kind: "loading" } | { kind: "error"; reason: string } | { kind: "ready" };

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

export function SafetyApprovalsPanel({ name }: { name: string }) {
  const [phase, setPhase] = useState<Phase>({ kind: "loading" });
  const [settings, setSettings] = useState<SafetySettings | null>(null);
  const [saved, setSaved] = useState<SafetySettingsDraft | null>(null);
  const [draft, setDraft] = useState<SafetySettingsDraft | null>(null);
  const [saving, setSaving] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const generation = useRef(0);

  const land = useCallback((read: AsyncRead<SafetySettings>) => {
    if (read.state === "ok") {
      const next = read.value;
      setSettings(next);
      const base = safetySettingsDraft(next);
      setSaved(base);
      setDraft(base);
      setPhase({ kind: "ready" });
    } else if (read.state === "error") {
      setPhase({ kind: "error", reason: read.reason });
    }
  }, []);

  const reload = useCallback(async () => {
    const token = ++generation.current;
    setPhase({ kind: "loading" });
    setActionError(null);
    setNotice(null);
    await settleRead(
      () => fetchBotSafetySettings(name),
      () => generation.current !== token,
      land,
    );
  }, [name, land]);

  useEffect(() => {
    let live = true;
    const token = ++generation.current;
    void settleRead(
      () => fetchBotSafetySettings(name),
      () => !live || generation.current !== token,
      land,
    );
    return () => {
      live = false;
    };
  }, [name, land]);

  const dirty = saved !== null && draft !== null && !safetySettingsEqual(saved, draft);

  const update = (patch: Partial<SafetySettingsDraft>) => {
    setNotice(null);
    setActionError(null);
    setDraft((current) => (current === null ? current : { ...current, ...patch }));
  };

  const save = async () => {
    if (!draft || !dirty || saving) return;
    setSaving(true);
    setActionError(null);
    setNotice(null);
    try {
      const payload = safetyPayload(draft);
      let next = await saveBotSafetySettings(name, payload);
      // An empty answer is not a confirmation; re-read instead of painting
      // the draft as saved.
      if (next.approval_mode === null && next.guardrails === null) next = await fetchBotSafetySettings(name);
      setSettings(next);
      const base = safetySettingsDraft(next);
      setSaved(base);
      setDraft(base);
      setNotice("Saved. The Gateway's answer is shown above.");
    } catch (err) {
      setActionError(errMsg(err));
    } finally {
      setSaving(false);
    }
  };

  if (phase.kind === "loading") {
    return (
      <output className="flex items-center gap-1.5 text-sm text-muted-foreground">
        <Loader2 className="size-3.5 animate-spin" /> Loading safety settings…
      </output>
    );
  }

  if (phase.kind === "error") {
    return (
      <div className="rounded-lg border border-destructive/40 bg-destructive/5 p-3 text-xs" role="alert">
        <p className="flex items-center gap-1.5 font-medium text-destructive">
          <AlertTriangle className="size-3.5" /> Could not load this bot&apos;s safety settings.
        </p>
        <p className="mt-1 font-mono text-xs text-muted-foreground">{phase.reason}</p>
        <Btn variant="ghost" className="mt-2" onClick={() => void reload()}>
          Try again
        </Btn>
      </div>
    );
  }

  if (!settings || !saved || !draft) return null;

  const guardrails = draft.guardrails;
  const duplicates = duplicateKeys(guardrails ?? []);

  return (
    <div className="space-y-3" data-panel="safety-approvals">
      <div className="rounded-lg border border-border/60 p-3">
        <p className="flex items-center gap-1.5 text-xs font-medium">
          <ShieldCheck className="size-3.5" /> Approval mode
        </p>
        <p className="mt-1 text-xs text-muted-foreground">
          Gateway reports: <span className="font-mono">{approvalModeLabel(settings.approval_mode)}</span>
        </p>
        {draft.approval_mode === null ? (
          <p className="mt-1 text-xs italic text-muted-foreground">
            No approval mode was reported, so none of the options below is preselected.
          </p>
        ) : null}
        {draft.approval_mode !== null && !isApprovalMode(draft.approval_mode) ? (
          <p className="mt-1 rounded-md border border-agent-status-attention/40 bg-agent-status-attention/5 px-2 py-1.5 text-xs text-agent-status-attention">
            The Gateway reported <span className="font-mono">{draft.approval_mode}</span>, a mode this build does not
            recognise. It is preserved verbatim unless you pick one below.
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
          Key/value pairs enforced by the Gateway. A value is sent as JSON when it parses as JSON, otherwise as the
          literal text.
        </p>
        {guardrails === null ? (
          <p className="mt-2 text-xs italic text-muted-foreground">
            Guardrails not reported by the Gateway.
          </p>
        ) : null}
        {guardrails !== null && guardrails.length === 0 ? (
          <p className="mt-2 text-xs italic text-muted-foreground">The Gateway reported no guardrails.</p>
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
              <input
                className={`${inputCls} flex-1`}
                value={entry.key}
                onChange={(event) => {
                  if (guardrails === null) return;
                  update({
                    guardrails: guardrails.map((row, i) => (i === index ? { ...row, key: event.target.value } : row)),
                  });
                }}
                placeholder="guardrail key"
                aria-label={`Guardrail ${index + 1} key`}
                disabled={saving}
              />
              <input
                className={`${inputCls} flex-1`}
                value={entry.text}
                onChange={(event) => {
                  if (guardrails === null) return;
                  update({
                    guardrails: guardrails.map((row, i) => (i === index ? { ...row, text: event.target.value } : row)),
                  });
                }}
                placeholder="value"
                aria-label={`Guardrail ${index + 1} value`}
                disabled={saving}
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
              guardrails: [...(guardrails ?? []), { id: newGuardrailRowId(), key: "", original: undefined, text: "" }],
            })
          }
        >
          <Plus className="size-3" /> Add guardrail
        </Btn>
      </div>

      <div className="flex flex-wrap items-center gap-2">
        <Btn onClick={() => void save()} disabled={!dirty || saving} title={dirty ? undefined : "No changes to save."}>
          {saving ? <Loader2 className="size-3.5 animate-spin" /> : <Save className="size-3.5" />}
          {saving ? "Saving" : "Save safety"}
        </Btn>
        <span className={`text-xs ${dirty ? "text-agent-status-attention" : "text-muted-foreground"}`}>
          {dirty ? "Unsaved changes" : "In sync with the Gateway"}
        </span>
      </div>

      {actionError ? (
        <p className="rounded-lg border border-destructive/40 bg-destructive/5 px-3 py-2 text-xs text-destructive" role="alert">
          {actionError}
        </p>
      ) : null}
      {notice ? (
        <p className="rounded-lg border border-agent-status-online/30 bg-agent-status-online/5 px-3 py-2 text-xs text-agent-status-online">
          {notice}
        </p>
      ) : null}
    </div>
  );
}
