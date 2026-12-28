"use client";

import { useCallback, useEffect, useRef, useState } from "react";
import { AlertTriangle, Loader2, Save } from "lucide-react";

import { Btn } from "@/components/ui";
import { errMsg } from "@/lib/http";
import { type AsyncRead, settleRead } from "@/lib/use-async-read";

export type Phase = { kind: "loading" } | { kind: "error"; reason: string } | { kind: "ready" };

type BotSettingsDraftOptions<TSettings, TDraft, TPayload> = {
  name: string;
  load: (name: string) => Promise<TSettings>;
  toDraft: (settings: TSettings) => TDraft;
  equal: (a: TDraft, b: TDraft) => boolean;
  buildPayload: (draft: TDraft) => TPayload;
  save: (name: string, payload: TPayload) => Promise<TSettings>;
  /** True when a save response is not a confirmation and the value must be re-read. */
  isUnconfirmed: (settings: TSettings) => boolean;
};

/**
 * Shared async load/reload/save state machine for per-bot settings panels.
 * Keeps the draft/saved/dirty logic and the stale-response guard in one place.
 */
export function useBotSettingsDraft<TSettings, TDraft, TPayload>({
  name,
  load,
  toDraft,
  equal,
  buildPayload,
  save,
  isUnconfirmed,
}: BotSettingsDraftOptions<TSettings, TDraft, TPayload>) {
  const [phase, setPhase] = useState<Phase>({ kind: "loading" });
  const [settings, setSettings] = useState<TSettings | null>(null);
  const [saved, setSaved] = useState<TDraft | null>(null);
  const [draft, setDraft] = useState<TDraft | null>(null);
  const [saving, setSaving] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const generation = useRef(0);

  const opts = useRef({ load, toDraft, equal, buildPayload, save, isUnconfirmed });
  opts.current = { load, toDraft, equal, buildPayload, save, isUnconfirmed };

  const land = useCallback((read: AsyncRead<TSettings>) => {
    if (read.state === "ok") {
      const next = read.value;
      setSettings(next);
      const base = opts.current.toDraft(next);
      setSaved(base);
      setDraft(base);
      setPhase({ kind: "ready" });
    } else if (read.state === "error") {
      setPhase({ kind: "error", reason: read.reason });
    }
  }, []);

  // Action-driven re-read: the loading resets belong to the event that asks
  // for them, not to the mount effect (whose initial state is already loading).
  const reload = useCallback(async () => {
    const token = ++generation.current;
    setPhase({ kind: "loading" });
    setActionError(null);
    setNotice(null);
    await settleRead(
      () => opts.current.load(name),
      () => generation.current !== token,
      land,
    );
  }, [name, land]);

  useEffect(() => {
    let live = true;
    const token = ++generation.current;
    void settleRead(
      () => opts.current.load(name),
      () => !live || generation.current !== token,
      land,
    );
    return () => {
      live = false;
    };
  }, [name, land]);

  const dirty = saved !== null && draft !== null && !equal(saved, draft);

  const update = (patch: Partial<TDraft>) => {
    setNotice(null);
    setActionError(null);
    setDraft((current) => (current === null ? current : { ...current, ...patch }));
  };

  const commit = async () => {
    if (!draft || !dirty || saving) return;
    setSaving(true);
    setActionError(null);
    setNotice(null);
    try {
      let next = await opts.current.save(name, opts.current.buildPayload(draft));
      // A response that is not a confirmation says nothing about what was stored;
      // re-read rather than painting the draft as if the server confirmed it.
      if (opts.current.isUnconfirmed(next)) next = await opts.current.load(name);
      setSettings(next);
      const base = opts.current.toDraft(next);
      setSaved(base);
      setDraft(base);
      setNotice("Saved. The Gateway's answer is shown above.");
    } catch (err) {
      setActionError(errMsg(err));
    } finally {
      setSaving(false);
    }
  };

  return {
    phase,
    settings,
    saved,
    draft,
    setDraft,
    saving,
    actionError,
    notice,
    dirty,
    update,
    reload,
    commit,
  };
}

export function SettingsLoading({ label }: { label: string }) {
  return (
    <output className="flex items-center gap-1.5 text-sm text-muted-foreground">
      <Loader2 className="size-3.5 animate-spin" /> {label}
    </output>
  );
}

export function SettingsLoadError({
  title,
  reason,
  onRetry,
}: {
  title: string;
  reason: string;
  onRetry: () => void;
}) {
  return (
    <div className="rounded-lg border border-destructive/40 bg-destructive/5 p-3 text-xs" role="alert">
      <p className="flex items-center gap-1.5 font-medium text-destructive">
        <AlertTriangle className="size-3.5" /> {title}
      </p>
      <p className="mt-1 font-mono text-xs text-muted-foreground">{reason}</p>
      <Btn variant="ghost" className="mt-2" onClick={onRetry}>
        Try again
      </Btn>
    </div>
  );
}

export function SettingsActionFooter({
  dirty,
  saving,
  saveLabel,
  savingLabel,
  onSave,
  actionError,
  notice,
}: {
  dirty: boolean;
  saving: boolean;
  saveLabel: string;
  savingLabel: string;
  onSave: () => void;
  actionError: string | null;
  notice: string | null;
}) {
  return (
    <>
      <div className="flex flex-wrap items-center gap-2">
        <Btn onClick={onSave} disabled={!dirty || saving} title={dirty ? undefined : "No changes to save."}>
          {saving ? <Loader2 className="size-3.5 animate-spin" /> : <Save className="size-3.5" />}
          {saving ? savingLabel : saveLabel}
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
    </>
  );
}
