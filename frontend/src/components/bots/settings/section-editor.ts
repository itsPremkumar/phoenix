/**
 * The edit state shared by every bot-settings form.
 *
 * A form owns exactly two things: the read (through `useAsyncRead`) and the
 * controls. This hook owns the rest:
 *
 *  - a draft that starts as the server's value and only gains keys the
 *    operator actually touched;
 *  - `dirtyFields`, the minimal PUT body: a field is included only when the
 *    draft differs from the value the Gateway confirmed. Unchanged fields are
 *    never sent back, so a save cannot overwrite a concurrent edit with a
 *    stale copy of a field nobody changed;
 *  - the save itself, carrying the `version` the section was read at as
 *    `expected_version` (omitted when the Gateway reported none);
 *  - the four save states (idle / saving / saved / refused-with-reason).
 *
 * The draft is derived, not copied: until the operator types, it IS the
 * server's value, so a fresh read paints immediately with no one-frame flash
 * of "not reported".
 */

import { useCallback, useMemo, useState } from "react";
import {
  type BotSettingEntry,
  type BotSettingSection,
  fetchBotSetting,
  type SectionValueMap,
  saveBotSetting,
} from "@/lib/bot-settings";
import { errMsg } from "@/lib/http";
import type { AsyncRead } from "@/lib/use-async-read";
import { useAsyncRead } from "@/lib/use-async-read";

/** Structural equality for the scalar/list values settings carry. */
function sameSettingValue(a: unknown, b: unknown): boolean {
  if (Object.is(a, b)) return true;
  if (Array.isArray(a) && Array.isArray(b)) {
    return a.length === b.length && a.every((item, index) => sameSettingValue(item, b[index]));
  }
  if (a && b && typeof a === "object" && typeof b === "object") {
    try {
      return JSON.stringify(a) === JSON.stringify(b);
    } catch {
      return false;
    }
  }
  return false;
}

/**
 * An untouched empty control is not an edit. If the server never reported the
 * field, an empty string or empty list is the control's resting state, not a
 * value the operator chose to write.
 */
function isEmptyValue(value: unknown): boolean {
  return value === "" || (Array.isArray(value) && value.length === 0);
}

/** The subset of `draft` that differs from `baseline` (exported for tests). */
export function changedSettingFields<T extends object>(draft: Partial<T>, baseline: T): Partial<T> {
  const changed: Partial<T> = {};
  for (const key of Object.keys(draft) as Array<keyof T>) {
    const value = draft[key];
    if (value === undefined) continue;
    const base = baseline[key];
    if (sameSettingValue(value, base)) continue;
    if (base === undefined && isEmptyValue(value)) continue;
    changed[key] = value;
  }
  return changed;
}

export interface SectionEditor<S extends BotSettingSection> {
  /** The last server-confirmed entry (read, or the PUT's answer). */
  entry: BotSettingEntry<S> | null;
  draft: Partial<SectionValueMap[S]>;
  setField<K extends keyof SectionValueMap[S]>(
    key: K,
    value: SectionValueMap[S][K] | undefined,
  ): void;
  /** The minimal PUT body: only fields that differ from the server's value. */
  dirtyFields: Partial<SectionValueMap[S]>;
  dirty: boolean;
  saving: boolean;
  saveError: string | null;
  saved: boolean;
  save(): Promise<void>;
}

export function useSectionEditor<S extends BotSettingSection>(
  name: string,
  section: S,
  read: AsyncRead<BotSettingEntry<S>>,
): SectionEditor<S> {
  // null means "not edited": the draft falls through to the server's value.
  const [draftState, setDraftState] = useState<Partial<SectionValueMap[S]> | null>(null);
  // The PUT's answer supersedes the read until the next read lands, so the
  // form shows what the Gateway confirmed without a loading flash.
  const [confirmed, setConfirmed] = useState<BotSettingEntry<S> | null>(null);
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [saved, setSaved] = useState(false);

  const entry = confirmed ?? (read.state === "ok" ? read.value : null);

  // A new read (mount, retry, bot or section switch) supersedes the draft.
  // This is a prop-driven reset, so it is adjusted during render - React's
  // supported pattern - instead of in an effect, which would paint one frame
  // of the old draft before clearing it.
  const [draftRead, setDraftRead] = useState(read);
  if (draftRead !== read) {
    setDraftRead(read);
    setDraftState(null);
    setConfirmed(null);
    setSaveError(null);
    setSaved(false);
  }

  const draft: Partial<SectionValueMap[S]> = useMemo(
    () => draftState ?? entry?.value ?? {},
    [draftState, entry],
  );

  const setField = useCallback(
    <K extends keyof SectionValueMap[S]>(key: K, value: SectionValueMap[S][K] | undefined) => {
      setDraftState((current) => ({ ...(current ?? entry?.value), [key]: value }));
      setSaved(false);
    },
    [entry],
  );

  const dirtyFields = useMemo(
    () => (entry ? changedSettingFields(draft, entry.value) : {}),
    [draft, entry],
  );

  const save = useCallback(async () => {
    if (!entry) return;
    if (Object.keys(dirtyFields).length === 0) return;
    setSaving(true);
    setSaveError(null);
    setSaved(false);
    try {
      const next = await saveBotSetting(
        name,
        section,
        dirtyFields as SectionValueMap[S],
        entry.version ?? undefined,
      );
      setConfirmed(next);
      setDraftState(next.value);
      setSaved(true);
    } catch (err) {
      setSaveError(errMsg(err));
    } finally {
      setSaving(false);
    }
  }, [name, section, entry, dirtyFields]);

  return {
    entry,
    draft,
    setField,
    dirtyFields,
    dirty: Object.keys(dirtyFields).length > 0,
    saving,
    saveError,
    saved,
    save,
  };
}

/** Convenience wrapper: load one bot settings section and wire it to the editor. */
export function useBotSettingSection<S extends BotSettingSection>(name: string, section: S) {
  const { read, reload } = useAsyncRead<BotSettingEntry<S>>({
    load: () => fetchBotSetting(name, section),
    deps: [name],
  });
  const editor = useSectionEditor(name, section, read);
  return { read, reload, editor };
}
