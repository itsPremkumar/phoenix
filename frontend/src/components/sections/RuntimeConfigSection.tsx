"use client";

/**
 * Runtime configuration.
 *
 * One editor per section from `GET /admin/config`, plus provider-key
 * management and a "reload from disk" control. The rules the surface keeps:
 *
 *   - A section the Gateway did not report renders as "not reported", never
 *     as an empty editor that would erase a stored value on save.
 *   - Save is dirty-only and carries the version that was loaded, so the
 *     Gateway's optimistic check can refuse a stale write with a 409 - which
 *     is shown as a conflict, not as a validation error.
 *   - A provider key is a write-only password input: it is cleared from state
 *     BEFORE the request is sent and the receipt only ever shows ref/status.
 *   - A failed read is named with the Gateway's reason (`errMsg`), never
 *     rendered as an empty list.
 */

import { useCallback, useMemo, useState } from "react";
import { KeyRound, Loader2, Plus, RefreshCw, Save, Trash2 } from "lucide-react";

import { Badge, Btn, Field, Notice, Section, UnavailableNotice, inputCls } from "@/components/ui";
import { errMsg } from "@/lib/http";
import {
  addProviderKey,
  configEditorText,
  configSaveFailure,
  configValuesEqual,
  deleteProviderKey,
  fetchRuntimeConfig,
  listProviderKeys,
  parseConfigEditorText,
  providerKeyStatusLabel,
  providerKeyStatusTone,
  reloadRuntimeConfig,
  runtimeSectionRows,
  sanitizeConfigValue,
  saveRuntimeConfigSection,
  type ProviderKeyRow,
  type RuntimeConfigEntry,
} from "@/lib/runtime-config";
import { useAsyncRead } from "@/lib/use-async-read";

export function RuntimeConfigSection() {
  const load = useCallback(() => fetchRuntimeConfig(), []);
  const { read, reload } = useAsyncRead({ load });
  const [savedEntries, setSavedEntries] = useState<Record<string, RuntimeConfigEntry>>({});
  const [reloadBusy, setReloadBusy] = useState(false);
  const [reloadError, setReloadError] = useState<string | null>(null);
  const [reloadNotice, setReloadNotice] = useState<string | null>(null);

  const onSaved = useCallback((entry: RuntimeConfigEntry) => {
    setSavedEntries((current) => ({ ...current, [entry.section]: entry }));
  }, []);

  const reloadFromDisk = async () => {
    if (reloadBusy) return;
    setReloadBusy(true);
    setReloadError(null);
    setReloadNotice(null);
    try {
      const result = await reloadRuntimeConfig();
      if (result.applied === false) {
        setReloadError(
          "The Gateway did not apply the reload; the running configuration is unchanged. Check the server log for the rejection reason.",
        );
        return;
      }
      setSavedEntries({});
      reload();
      setReloadNotice(
        result.applied === true
          ? `Reloaded from disk${result.version !== null ? ` (version ${result.version})` : ""}.`
          : "Reload requested, but the Gateway did not report whether it was applied.",
      );
    } catch (err) {
      setReloadError(errMsg(err));
    } finally {
      setReloadBusy(false);
    }
  };

  return (
    <Section
      title="Runtime configuration"
      hint="Edit the configuration the Gateway serves, rotate provider keys, or re-read the files on disk. Values are redacted by the server before they reach this page."
      actions={
        <Btn variant="ghost" onClick={() => void reloadFromDisk()} disabled={reloadBusy}>
          {reloadBusy ? <Loader2 className="size-3.5 animate-spin" /> : <RefreshCw className="size-3.5" />}
          Reload from disk
        </Btn>
      }
    >
      {read.state === "loading" ? (
        <p className="flex items-center gap-1.5 text-sm text-muted-foreground" role="status">
          <Loader2 className="size-3.5 animate-spin" /> Loading runtime configuration…
        </p>
      ) : read.state === "error" ? (
        <UnavailableNotice what="the runtime configuration" reason={read.reason} onRetry={reload} />
      ) : (
        <div className="space-y-4">
          {reloadError ? <Notice tone="warn" message={reloadError} /> : null}
          {reloadNotice ? <Notice tone="neutral" message={reloadNotice} /> : null}
          {runtimeSectionRows(read.value).map((row) => {
            const entry = savedEntries[row.id] ?? row.entry;
            return (
              <SectionEditor
                key={`${row.id}:${entry?.version ?? "none"}:${entry?.updatedAt ?? "none"}`}
                sectionId={row.id}
                label={row.label}
                entry={entry}
                onSaved={onSaved}
              />
            );
          })}
          <ProviderKeysCard />
        </div>
      )}
    </Section>
  );
}

/* ── One section editor ─────────────────────────────────────────────────── */

function SectionEditor({
  sectionId,
  label,
  entry,
  onSaved,
}: {
  sectionId: string;
  label: string;
  entry: RuntimeConfigEntry | null;
  onSaved: (entry: RuntimeConfigEntry) => void;
}) {
  const [text, setText] = useState(() => (entry?.hasValue ? configEditorText(entry.value) : ""));
  const [baseline, setBaseline] = useState<unknown>(entry?.hasValue ? entry.value : undefined);
  const [version, setVersion] = useState<number | null>(entry?.version ?? null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const parsed = useMemo(() => parseConfigEditorText(text), [text]);
  const dirty = parsed.ok && entry?.hasValue === true && !configValuesEqual(parsed.value, baseline);
  const sanitized = parsed.ok ? sanitizeConfigValue(parsed.value) : undefined;
  const stripped = parsed.ok && !configValuesEqual(sanitized, parsed.value);

  const save = async () => {
    if (!parsed.ok || !dirty || saving || !entry) return;
    setSaving(true);
    setError(null);
    setNotice(null);
    try {
      const next = await saveRuntimeConfigSection(sectionId, parsed.value, version);
      if (next.hasValue) {
        setBaseline(next.value);
        setText(configEditorText(next.value));
      } else {
        // A write that answers without a value says nothing about what was
        // stored; keep the operator's text but do not claim it was echoed.
        setBaseline(parsed.value);
      }
      setVersion(next.version);
      setNotice("Saved.");
      onSaved(next);
    } catch (err) {
      setError(configSaveFailure(err));
    } finally {
      setSaving(false);
    }
  };

  if (entry === null) {
    return (
      <section
        className="rounded-xl border border-border/60 bg-card/40 p-3"
        data-runtime-section={sectionId}
      >
        <header className="flex flex-wrap items-center gap-2">
          <h3 className="text-xs font-semibold">{label}</h3>
          <Badge tone="amber">not reported</Badge>
        </header>
        <p className="mt-1 text-[11px] text-muted-foreground">
          The Gateway did not report this section, so there is nothing to edit here.
        </p>
      </section>
    );
  }

  return (
    <section
      className="rounded-xl border border-border/60 bg-card/40 p-3"
      data-runtime-section={sectionId}
    >
      <header className="flex flex-wrap items-center gap-2">
        <h3 className="text-xs font-semibold">{label}</h3>
        <Badge tone={entry.version === null ? "amber" : "gray"}>
          version {entry.version ?? "not reported"}
        </Badge>
        <span className="text-[10px] text-muted-foreground">source: {entry.source ?? "not reported"}</span>
        <span className="text-[10px] text-muted-foreground">updated: {entry.updatedAt ?? "not reported"}</span>
      </header>

      {!entry.hasValue ? (
        <p className="mt-2 text-[11px] italic text-muted-foreground">
          The Gateway reported this section without a value. Nothing is shown rather than an empty
          document that would overwrite what is stored.
        </p>
      ) : (
        <>
          <Field
            label={`${label} value (JSON)`}
            hint="The server redacts credentials before sending this value; credential-shaped fields are stripped again before saving."
            className="mt-2"
          >
            <textarea
              className={`${inputCls} min-h-40 font-mono`}
              value={text}
              onChange={(event) => {
                setText(event.target.value);
                setNotice(null);
                setError(null);
              }}
              spellCheck={false}
              aria-label={`${label} JSON value`}
            />
          </Field>

          {!parsed.ok ? (
            <p className="mt-1 text-[11px] text-destructive" role="alert">
              Invalid JSON: {parsed.error}
            </p>
          ) : null}
          {stripped ? (
            <p className="mt-1 text-[11px] text-amber-500">
              Credential-shaped fields are stripped before this value is saved.
            </p>
          ) : null}

          <div className="mt-2 flex flex-wrap items-center gap-2">
            <Btn onClick={() => void save()} disabled={!parsed.ok || !dirty || saving}>
              {saving ? <Loader2 className="size-3.5 animate-spin" /> : <Save className="size-3.5" />}
              {saving ? "Saving" : "Save section"}
            </Btn>
            <span className={`text-[10px] ${dirty ? "text-amber-500" : "text-muted-foreground"}`}>
              {dirty ? "Unsaved changes" : "In sync with the Gateway"}
            </span>
          </div>

          {error ? (
            <div className="mt-2">
              <Notice tone="warn" message={error} />
            </div>
          ) : null}
          {notice ? (
            <div className="mt-2">
              <Notice message={notice} />
            </div>
          ) : null}
        </>
      )}
    </section>
  );
}

/* ── Provider keys ─────────────────────────────────────────────────────── */

function ProviderKeysCard() {
  const [providerId, setProviderId] = useState("");
  const [loadedFor, setLoadedFor] = useState<string | null>(null);
  const [keys, setKeys] = useState<ProviderKeyRow[] | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [keyInput, setKeyInput] = useState("");
  const [adding, setAdding] = useState(false);
  const [removing, setRemoving] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const refreshKeys = async (id: string) => {
    const rows = await listProviderKeys(id);
    setLoadedFor(id);
    setKeys(rows);
  };

  const loadKeys = async (id: string) => {
    const trimmed = id.trim();
    if (!trimmed) return;
    setLoading(true);
    setError(null);
    setActionError(null);
    setNotice(null);
    try {
      await refreshKeys(trimmed);
    } catch (err) {
      setLoadedFor(trimmed);
      setKeys(null);
      setError(errMsg(err));
    } finally {
      setLoading(false);
    }
  };

  const addKey = async () => {
    const id = providerId.trim();
    const secret = keyInput;
    if (!id || !secret || adding) return;
    // The secret leaves React state before the request starts; `secret` is a
    // local binding that dies with this call and is never rendered again.
    setKeyInput("");
    setAdding(true);
    setActionError(null);
    setNotice(null);
    try {
      const receipt = await addProviderKey(id, secret);
      setNotice(
        `Key added${receipt.ref ? ` (${receipt.ref})` : ""}${receipt.status ? ` — ${receipt.status}` : ""}. The value is never shown again.`,
      );
      try {
        await refreshKeys(id);
      } catch (err) {
        setActionError(`The key was added, but the list could not be refreshed: ${errMsg(err)}`);
      }
    } catch (err) {
      setActionError(errMsg(err));
    } finally {
      setAdding(false);
    }
  };

  const removeKey = async (ref: string) => {
    const id = providerId.trim();
    if (!id || removing !== null) return;
    const confirmed =
      typeof window === "undefined"
        ? true
        : window.confirm(`Remove provider key ${ref}? This cannot be undone.`);
    if (!confirmed) return;
    setRemoving(ref);
    setActionError(null);
    setNotice(null);
    try {
      const removed = await deleteProviderKey(id, ref);
      if (removed === true) {
        setNotice(`Key ${ref} removed.`);
        await refreshKeys(id);
      } else if (removed === false) {
        setActionError(`The Gateway did not remove key ${ref}.`);
      } else {
        setActionError(
          `The Gateway did not report whether key ${ref} was removed; reload the list to check.`,
        );
      }
    } catch (err) {
      setActionError(errMsg(err));
    } finally {
      setRemoving(null);
    }
  };

  return (
    <section className="rounded-xl border border-border/60 bg-card/40 p-3" data-panel="provider-keys">
      <header className="flex items-center gap-1.5">
        <KeyRound className="size-3.5" />
        <h3 className="text-xs font-semibold">Provider keys</h3>
      </header>
      <p className="mt-0.5 text-[10px] text-muted-foreground">
        The server returns references and status only. A new key is write-only: it is sent once and
        never shown again.
      </p>

      <div className="mt-2 flex flex-wrap items-center gap-1.5">
        <input
          className={`${inputCls} min-w-40 flex-1`}
          value={providerId}
          onChange={(event) => setProviderId(event.target.value)}
          placeholder="provider id"
          aria-label="provider id"
        />
        <Btn
          variant="ghost"
          onClick={() => void loadKeys(providerId)}
          disabled={loading || !providerId.trim()}
        >
          {loading ? <Loader2 className="size-3.5 animate-spin" /> : null}
          Load keys
        </Btn>
      </div>

      {error ? (
        <div className="mt-2">
          <UnavailableNotice
            what={`keys for ${loadedFor ?? (providerId.trim() || "this provider")}`}
            reason={error}
            onRetry={() => void loadKeys(providerId)}
            retrying={loading}
          />
        </div>
      ) : null}

      {!error && keys === null && !loading ? (
        <p className="mt-2 text-[11px] italic text-muted-foreground">
          Load a provider to see its key references.
        </p>
      ) : null}

      {!error && keys !== null ? (
        keys.length === 0 ? (
          <p className="mt-2 text-[11px] italic text-muted-foreground">
            The Gateway reported no keys for {loadedFor}.
          </p>
        ) : (
          <ul className="mt-2 space-y-1">
            {keys.map((row) => (
              <li
                key={row.ref}
                className="flex flex-wrap items-center gap-2 rounded-md border border-border/50 bg-card/40 px-2 py-1.5"
              >
                <span className="min-w-0 flex-1 truncate font-mono text-xs">{row.ref}</span>
                <Badge tone={providerKeyStatusTone(row.status)}>
                  {providerKeyStatusLabel(row.status)}
                </Badge>
                <span className="text-[10px] text-muted-foreground">
                  added: {row.addedAt ?? "not reported"}
                </span>
                <Btn
                  variant="danger"
                  className="!px-2 !py-1 text-[11px]"
                  onClick={() => void removeKey(row.ref)}
                  disabled={removing !== null}
                >
                  {removing === row.ref ? (
                    <Loader2 className="size-3 animate-spin" />
                  ) : (
                    <Trash2 className="size-3" />
                  )}
                  Remove
                </Btn>
              </li>
            ))}
          </ul>
        )
      ) : null}

      <div className="mt-3 flex flex-wrap items-center gap-1.5">
        <input
          type="password"
          autoComplete="new-password"
          spellCheck={false}
          className={`${inputCls} min-w-40 flex-1`}
          value={keyInput}
          onChange={(event) => setKeyInput(event.target.value)}
          placeholder="new provider key (write-only)"
          aria-label="new provider key"
        />
        <Btn
          onClick={() => void addKey()}
          disabled={adding || !providerId.trim() || !keyInput}
        >
          {adding ? <Loader2 className="size-3.5 animate-spin" /> : <Plus className="size-3.5" />}
          Add key
        </Btn>
      </div>
      <p className="mt-1 text-[10px] text-muted-foreground">
        The input clears as soon as you submit. The value is never stored in this page and is never
        shown again.
      </p>

      {actionError ? (
        <div className="mt-2">
          <Notice tone="warn" message={actionError} />
        </div>
      ) : null}
      {notice ? (
        <div className="mt-2">
          <Notice message={notice} />
        </div>
      ) : null}
    </section>
  );
}
