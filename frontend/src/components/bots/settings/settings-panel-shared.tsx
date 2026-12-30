"use client";

import { AlertTriangle, Check, Loader2, RefreshCw, Save, Search } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";

import { Btn, inputCls } from "@/components/ui";
import { mergeNames, reportedState } from "@/lib/bot-tools-settings";
import { errMsg } from "@/lib/http";
import { type AsyncRead, settleRead } from "@/lib/use-async-read";

export type Phase = { kind: "loading" } | { kind: "error"; reason: string } | { kind: "ready" };

export type SettingsResourcePhase<T> =
  { kind: "loading" } | { kind: "error"; reason: string } | { kind: "ready"; settings: T };

/**
 * Shared async load/reload state for per-bot settings panels that keep local
 * draft state and use settleRead's stale-response guard.
 */
export function useSettingsPanelResource<T>({
  name,
  load,
  resetDrafts,
}: {
  name: string;
  load: (name: string) => Promise<T>;
  resetDrafts: () => void;
}) {
  const [phase, setPhase] = useState<SettingsResourcePhase<T>>({ kind: "loading" });
  const [actionError, setActionError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const loadRef = useRef(load);
  loadRef.current = load;
  const resetRef = useRef(resetDrafts);
  resetRef.current = resetDrafts;

  const land = useCallback((read: AsyncRead<T>) => {
    if (read.state === "ok") setPhase({ kind: "ready", settings: read.value });
    else if (read.state === "error") setPhase({ kind: "error", reason: read.reason });
  }, []);

  // Action-driven re-read: the loading resets belong to the event that asks
  // for them, not to the mount effect (whose initial state is already loading).
  const reload = useCallback(async () => {
    setPhase({ kind: "loading" });
    setActionError(null);
    setNotice(null);
    resetRef.current();
    await settleRead(
      () => loadRef.current(name),
      () => false,
      land,
    );
  }, [name, land]);

  useEffect(() => {
    let live = true;
    void settleRead(
      () => loadRef.current(name),
      () => !live,
      land,
    );
    return () => {
      live = false;
    };
  }, [name, land]);

  const clearAction = useCallback(() => {
    clearSettingsActionState(setActionError, setNotice);
  }, []);

  return { phase, setPhase, actionError, setActionError, notice, setNotice, reload, clearAction };
}

export function normalizeSearchQuery(value: string): string {
  return value.trim().toLowerCase();
}

export function matchesSearchQuery(query: string, value: string): boolean {
  return !query || value.toLowerCase().includes(query);
}

/** Clear the previous action outcome before a new edit or action starts. */
export function clearSettingsActionState(
  setActionError: (value: string | null) => void,
  setNotice: (value: string | null) => void,
) {
  setNotice(null);
  setActionError(null);
}

interface SettingsActionOptions {
  busy: boolean;
  setBusy: (value: boolean) => void;
  setActionError: (value: string | null) => void;
  setNotice: (value: string | null) => void;
  run: () => Promise<void>;
}

/** Run a settings action with the shared busy/error/notice envelope. */
export async function runSettingsAction({
  busy,
  setBusy,
  setActionError,
  setNotice,
  run,
}: SettingsActionOptions): Promise<void> {
  if (busy) return;
  setBusy(true);
  setActionError(null);
  setNotice(null);
  try {
    await run();
  } catch (err) {
    setActionError(errMsg(err));
  } finally {
    setBusy(false);
  }
}

/** Render the loading/error state for a draft-based settings panel, or null when ready. */
export function renderSettingsLoadState(
  phase: Phase,
  loadingLabel: string,
  errorTitle: string,
  onRetry: () => void,
): React.ReactNode | null {
  if (phase.kind === "loading") return <SettingsLoading label={loadingLabel} />;
  if (phase.kind === "error")
    return <SettingsLoadError title={errorTitle} reason={phase.reason} onRetry={onRetry} />;
  return null;
}

/** Render loading/error for settings panels that use the shared panel chrome. */
export function renderSettingsPanelLoadState(
  phase: { kind: string; reason?: string },
  props: {
    title: string;
    loadingMessage: string;
    errorTitle: string;
    panel?: string;
    onRetry: () => void;
    headingClassName?: string;
  },
): React.ReactNode | null {
  if (phase.kind === "loading") {
    return (
      <SettingsPanelLoading
        title={props.title}
        message={props.loadingMessage}
        {...(props.panel !== undefined ? { panel: props.panel } : {})}
        {...(props.headingClassName !== undefined
          ? { headingClassName: props.headingClassName }
          : {})}
      />
    );
  }
  if (phase.kind === "error") {
    return (
      <SettingsPanelError
        title={props.title}
        errorTitle={props.errorTitle}
        reason={phase.reason ?? ""}
        {...(props.panel !== undefined ? { panel: props.panel } : {})}
        onRetry={props.onRetry}
        {...(props.headingClassName !== undefined
          ? { headingClassName: props.headingClassName }
          : {})}
      />
    );
  }
  return null;
}

/** Save only when the draft differs, using the shared action envelope. */
export async function runSaveAction({
  dirty,
  ...action
}: { dirty: boolean } & SettingsActionOptions): Promise<void> {
  if (!dirty) return;
  await runSettingsAction(action);
}

/**
 * A save response that omitted a list we just wrote is not evidence the list is
 * gone. Re-read when any written list came back as null.
 */
export async function reloadIfSavedListsLost<T>(opts: {
  saved: T;
  pairs: Array<{ selected: string[] | null; savedValue: string[] | null }>;
  reload: () => Promise<T>;
}): Promise<T> {
  const lost = opts.pairs.some((pair) => pair.selected !== null && pair.savedValue === null);
  return lost ? opts.reload() : opts.saved;
}

/**
 * Save a selection-based settings panel: run the save action, clear the draft,
 * re-read when the server omitted a list we just wrote, then apply the result.
 * Preserves the original ordering so draft clears before the confirmation reload.
 */
export async function runSelectionSave<TSaved>(opts: {
  dirty: boolean;
  saving: boolean;
  setSaving: (value: boolean) => void;
  setActionError: (value: string | null) => void;
  setNotice: (value: string | null) => void;
  save: () => Promise<TSaved>;
  clearDraft: () => void;
  pairs: (saved: TSaved) => Array<{ selected: string[] | null; savedValue: string[] | null }>;
  reload: () => Promise<TSaved>;
  apply: (next: TSaved) => void;
}): Promise<void> {
  await runSaveAction({
    dirty: opts.dirty,
    busy: opts.saving,
    setBusy: opts.setSaving,
    setActionError: opts.setActionError,
    setNotice: opts.setNotice,
    run: async () => {
      const saved = await opts.save();
      opts.clearDraft();
      const next = await reloadIfSavedListsLost({
        saved,
        pairs: opts.pairs(saved),
        reload: opts.reload,
      });
      opts.apply(next);
      opts.setNotice("Saved. The Gateway's stored answer is shown above.");
    },
  });
}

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
    if (!draft || !dirty) return;
    await runSettingsAction({
      busy: saving,
      setBusy: setSaving,
      setActionError,
      setNotice,
      run: async () => {
        let next = await opts.current.save(name, opts.current.buildPayload(draft));
        // A response that is not a confirmation says nothing about what was stored;
        // re-read rather than painting the draft as if the server confirmed it.
        if (opts.current.isUnconfirmed(next)) next = await opts.current.load(name);
        setSettings(next);
        const base = opts.current.toDraft(next);
        setSaved(base);
        setDraft(base);
        setNotice("Saved. The Gateway's answer is shown above.");
      },
    });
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
    <div
      className="rounded-lg border border-destructive/40 bg-destructive/5 p-3 text-xs"
      role="alert"
    >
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
        <Btn
          onClick={onSave}
          disabled={!dirty || saving}
          title={dirty ? undefined : "No changes to save."}
        >
          {saving ? <Loader2 className="size-3.5 animate-spin" /> : <Save className="size-3.5" />}
          {saving ? savingLabel : saveLabel}
        </Btn>
        <span
          className={`text-xs ${dirty ? "text-agent-status-attention" : "text-muted-foreground"}`}
        >
          {dirty ? "Unsaved changes" : "In sync with the Gateway"}
        </span>
      </div>

      {actionError ? (
        <p
          className="rounded-lg border border-destructive/40 bg-destructive/5 px-3 py-2 text-xs text-destructive"
          role="alert"
        >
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

export function SettingsPanelLoading({
  title,
  message,
  panel,
  headingClassName = "mb-2",
}: {
  title: string;
  message: string;
  panel?: string;
  headingClassName?: string;
}) {
  return (
    <output className="block rounded-xl border border-border/60 bg-card/40 p-4" data-panel={panel}>
      <h2
        className={`${headingClassName} text-xs font-semibold uppercase tracking-wide text-muted-foreground`}
      >
        {title}
      </h2>
      <p className="text-sm text-muted-foreground">{message}</p>
    </output>
  );
}

export function SettingsPanelError({
  title,
  errorTitle,
  reason,
  panel,
  onRetry,
  headingClassName = "mb-2",
}: {
  title: string;
  errorTitle: string;
  reason: string;
  panel?: string;
  onRetry: () => void;
  headingClassName?: string;
}) {
  return (
    <section
      className="rounded-xl border border-destructive/40 bg-destructive/5 p-4"
      role="alert"
      data-panel={panel}
    >
      <h2
        className={`${headingClassName} text-xs font-semibold uppercase tracking-wide text-muted-foreground`}
      >
        {title}
      </h2>
      <p className="flex items-start gap-2 text-sm text-destructive">
        <AlertTriangle className="mt-0.5 size-3.5 shrink-0" />
        <span>
          <span className="font-medium">{errorTitle}</span> The gateway said:{" "}
          <span className="font-mono text-xs">{reason}</span>
        </span>
      </p>
      <Btn variant="ghost" className="mt-3" onClick={onRetry}>
        <RefreshCw className="size-3" /> Retry
      </Btn>
    </section>
  );
}

export function SettingsSearchInput({
  value,
  onChange,
  placeholder,
  ariaLabel,
}: {
  value: string;
  onChange: (value: string) => void;
  placeholder: string;
  ariaLabel: string;
}) {
  return (
    <div className="relative">
      <Search className="absolute left-2.5 top-1/2 size-3.5 -translate-y-1/2 text-muted-foreground" />
      <input
        value={value}
        onChange={(e) => onChange(e.target.value)}
        placeholder={placeholder}
        className={`${inputCls} pl-8`}
        aria-label={ariaLabel}
      />
    </div>
  );
}

export function SettingsActionMessages({
  actionError,
  notice,
}: {
  actionError: string | null;
  notice: string | null;
}) {
  return (
    <>
      {actionError && (
        <div
          className="rounded-lg border border-destructive/40 bg-destructive/5 p-2.5 text-xs text-destructive"
          role="alert"
        >
          {actionError}
        </div>
      )}
      {notice && (
        <output className="block rounded-lg border border-border/60 bg-muted/30 p-2.5 text-xs text-muted-foreground">
          {notice}
        </output>
      )}
    </>
  );
}

export function SelectionToggleRow({
  item,
  reported,
  checked,
  disabled,
  ariaLabel,
  onToggle,
}: {
  item: string;
  /** The server's reported list, or `null` when it did not report one. */
  reported: readonly string[] | null;
  checked: boolean;
  disabled: boolean;
  ariaLabel: string;
  onToggle: (enabled: boolean) => void;
}) {
  const state = reportedState(reported, item);
  return (
    <li className="flex items-center gap-2 rounded-lg border border-border/50 px-2.5 py-1.5">
      <button
        type="button"
        role="switch"
        aria-checked={checked}
        aria-label={ariaLabel}
        disabled={disabled}
        onClick={() => onToggle(!checked)}
        className={`relative h-5 w-9 shrink-0 rounded-full transition-colors ${
          checked ? "bg-primary" : "bg-muted"
        } disabled:opacity-40`}
      >
        <span
          className={`absolute top-0.5 size-4 rounded-full bg-white shadow transition-all ${
            checked ? "left-[18px]" : "left-0.5"
          }`}
        />
      </button>
      <span className="min-w-0 flex-1 truncate font-mono text-xs">{item}</span>
      <span
        className={`shrink-0 rounded-full border px-1.5 py-0.5 text-xs ${
          state === "enabled"
            ? "border-agent-status-online/40 bg-agent-status-online/10 text-agent-status-online"
            : state === "disabled"
              ? "border-border/60 bg-muted/30 text-muted-foreground"
              : "border-agent-status-attention/40 bg-agent-status-attention/10 text-agent-status-attention"
        }`}
      >
        {state}
      </span>
    </li>
  );
}

export function SettingsPanelHeader({
  title,
  description,
  onRefresh,
  refreshDisabled,
}: {
  title: string;
  description: string;
  onRefresh: () => void;
  refreshDisabled?: boolean;
}) {
  return (
    <header className="flex flex-wrap items-start justify-between gap-2">
      <div>
        <h2 className="text-xs font-semibold uppercase tracking-wide text-muted-foreground">
          {title}
        </h2>
        <p className="mt-0.5 text-xs text-muted-foreground">{description}</p>
      </div>
      <Btn variant="ghost" onClick={onRefresh} disabled={refreshDisabled}>
        <RefreshCw className="size-3" /> Refresh
      </Btn>
    </header>
  );
}

export function SelectionSaveBar({
  dirty,
  saving,
  onSave,
}: {
  dirty: boolean;
  saving: boolean;
  onSave: () => void;
}) {
  return (
    <div className="flex flex-wrap items-center gap-2 border-t border-border/50 pt-3">
      <Btn onClick={onSave} disabled={!dirty || saving}>
        {saving ? <Loader2 className="size-3.5 animate-spin" /> : <Check className="size-3.5" />}
        {saving ? "Saving" : "Save changes"}
      </Btn>
      <span className="text-xs text-muted-foreground">
        {dirty ? "Your changes replace the stored selection." : "No changes to save."}
      </span>
    </div>
  );
}

export function SettingsPanelVersionMeta({
  version,
  updatedAt,
}: {
  version: string | number | null | undefined;
  updatedAt: string | null | undefined;
}) {
  return (
    <p className="text-xs text-muted-foreground">
      Version {version ?? "not reported"} · updated {updatedAt ?? "not reported"}
    </p>
  );
}

interface SelectionRowsProps {
  items: string[];
  reported: readonly string[] | null;
  selected: string[] | null;
  disabled: boolean;
  ariaLabel: (item: string, checked: boolean) => string;
  onToggle: (item: string, enabled: boolean) => void;
  className?: string;
}

export function SelectionRows({
  items,
  reported,
  selected,
  disabled,
  ariaLabel,
  onToggle,
  className,
}: SelectionRowsProps) {
  return (
    <ul className={className ?? "space-y-1"}>
      {items.map((item) => {
        const checked = selected?.includes(item) ?? false;
        return (
          <SelectionToggleRow
            key={item}
            item={item}
            reported={reported}
            checked={checked}
            disabled={disabled}
            ariaLabel={ariaLabel(item, checked)}
            onToggle={(enabled) => onToggle(item, enabled)}
          />
        );
      })}
    </ul>
  );
}

export function FilteredSelectionList({
  names,
  filtered,
  reported,
  selected,
  disabled,
  ariaLabel,
  onToggle,
  emptyMessage,
  noMatchMessage,
  listClassName,
  messageClassName,
}: Omit<SelectionRowsProps, "items" | "className"> & {
  names: string[];
  filtered: string[];
  emptyMessage: React.ReactNode;
  noMatchMessage: React.ReactNode;
  listClassName?: string;
  messageClassName?: string;
}) {
  const messageCls = `text-xs italic text-muted-foreground${messageClassName ? ` ${messageClassName}` : ""}`;
  if (names.length === 0) {
    return <p className={messageCls}>{emptyMessage}</p>;
  }
  if (filtered.length === 0) {
    return <p className={messageCls}>{noMatchMessage}</p>;
  }
  return (
    <SelectionRows
      items={filtered}
      reported={reported}
      selected={selected}
      disabled={disabled}
      ariaLabel={ariaLabel}
      onToggle={onToggle}
      {...(listClassName !== undefined ? { className: listClassName } : {})}
    />
  );
}

/** One catalogue list with per-name switches, honest about an unreported baseline. */
export function NameList({
  title,
  available,
  reported,
  selected,
  disabled,
  matches,
  onToggle,
}: {
  title: string;
  available: string[];
  /** The server's list, or `null` when it did not report one. */
  reported: string[] | null;
  /** The draft (or the reported list when untouched). */
  selected: string[] | null;
  disabled: boolean;
  matches: (value: string) => boolean;
  onToggle: (name: string, enabled: boolean) => void;
}) {
  const names = mergeNames(available, reported);
  const filtered = names.filter(matches);
  const noun = title.toLowerCase();

  return (
    <div data-list={noun}>
      <div className="flex items-center justify-between gap-2">
        <p className="text-xs font-medium">{title}</p>
        <span className="text-xs text-muted-foreground">
          {reported === null ? "not reported" : `${reported.length} enabled`}
        </span>
      </div>

      {reported === null && (
        <p className="mt-1 text-xs text-muted-foreground">
          The Gateway did not report the enabled {noun} for this bot. Nothing is shown as enabled.
        </p>
      )}

      <FilteredSelectionList
        names={names}
        filtered={filtered}
        reported={reported}
        selected={selected}
        disabled={disabled}
        ariaLabel={(item, checked) => `${checked ? "Disable" : "Enable"} ${item}`}
        onToggle={onToggle}
        emptyMessage={`No ${noun} were offered for this bot.`}
        noMatchMessage="Nothing matches the search."
        listClassName="mt-1.5 space-y-1"
        messageClassName="mt-1"
      />
    </div>
  );
}
