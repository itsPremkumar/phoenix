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

import { useCallback, useEffect, useMemo, useState } from "react";
import { KeyRound, Loader2, Plus, RefreshCw, Save, SlidersHorizontal, Trash2 } from "lucide-react";

import { Badge, Btn, Field, Notice, Section, UnavailableNotice, inputCls } from "@/components/ui";
import { ConfirmDialog } from "@/components/primitives/overlays/ConfirmDialog";
import { errMsg } from "@/lib/http";
import { readServerPreference } from "@/lib/preferences";
import {
  UI_PAGE_SIZE_MAX,
  UI_PAGE_SIZE_MIN,
  UI_REFRESH_MIN_MS,
  UI_THEME_IDS,
  addProviderKey,
  configEditorText,
  configSaveFailure,
  configValuesEqual,
  deleteProviderKey,
  fetchRuntimeConfig,
  listProviderKeys,
  mergeUiDefaults,
  normalizeUiDefaults,
  parseConfigEditorText,
  providerKeyStatusLabel,
  providerKeyStatusTone,
  reloadRuntimeConfig,
  resolveUiDefaults,
  runtimeSection,
  runtimeSectionRows,
  sanitizeConfigValue,
  saveRuntimeConfigSection,
  uiDefaultsDocument,
  uiDefaultsProblems,
  type ProviderKeyRow,
  type RuntimeConfigEntry,
  type UiDefaults,
  type UiOverrides,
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

  // The `[ui]` panel edits the same workspace_settings section the JSON editor
  // below owns, so it reads the editor's latest saved entry first.
  const configValue = read.state === "ok" ? read.value : null;
  const workspaceEntry = configValue
    ? (savedEntries["workspace_settings"] ?? runtimeSection(configValue, "workspace_settings"))
    : null;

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
          <UiDefaultsCard
            key={`ui:${workspaceEntry?.version ?? "none"}:${workspaceEntry?.updatedAt ?? "none"}`}
            entry={workspaceEntry}
            onSaved={onSaved}
          />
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
        <p className="mt-1 text-xs text-muted-foreground">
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
        <span className="text-xs text-muted-foreground">source: {entry.source ?? "not reported"}</span>
        <span className="text-xs text-muted-foreground">updated: {entry.updatedAt ?? "not reported"}</span>
      </header>

      {!entry.hasValue ? (
        <p className="mt-2 text-xs italic text-muted-foreground">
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
            <p className="mt-1 text-xs text-destructive" role="alert">
              Invalid JSON: {parsed.error}
            </p>
          ) : null}
          {stripped ? (
            <p className="mt-1 text-xs text-agent-status-attention">
              Credential-shaped fields are stripped before this value is saved.
            </p>
          ) : null}

          <div className="mt-2 flex flex-wrap items-center gap-2">
            <Btn onClick={() => void save()} disabled={!parsed.ok || !dirty || saving}>
              {saving ? <Loader2 className="size-3.5 animate-spin" /> : <Save className="size-3.5" />}
              {saving ? "Saving" : "Save section"}
            </Btn>
            <span className={`text-xs ${dirty ? "text-agent-status-attention" : "text-muted-foreground"}`}>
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

/* ── UI defaults ───────────────────────────────────────────────────────── */

/**
 * `[ui]` workspace defaults with the per-user overrides that win over them.
 *
 * A structured editor for the `[ui]` subtree of workspace_settings: theme,
 * locale and page size (overridable per user) plus the pagination and refresh
 * cadences. Bounds are enforced before save, and the effective value for this
 * user is previewed with its source, so a fallback is never shown as if the
 * operator had chosen it.
 */
function UiDefaultsCard({
  entry,
  onSaved,
}: {
  entry: RuntimeConfigEntry | null;
  onSaved: (entry: RuntimeConfigEntry) => void;
}) {
  const defaults = useMemo(() => normalizeUiDefaults(entry?.value), [entry?.value]);
  const [overrides, setOverrides] = useState<UiOverrides>({});
  const [themeId, setThemeId] = useState(defaults.themeId ?? "");
  const [locale, setLocale] = useState(defaults.locale ?? "");
  const [pageSize, setPageSize] = useState(defaults.pageSize === null ? "" : String(defaults.pageSize));
  const [defaultPageSize, setDefaultPageSize] = useState(
    defaults.pagination.defaultPageSize === null ? "" : String(defaults.pagination.defaultPageSize),
  );
  const [maxPageSize, setMaxPageSize] = useState(
    defaults.pagination.maxPageSize === null ? "" : String(defaults.pagination.maxPageSize),
  );
  const [listRefreshMs, setListRefreshMs] = useState(
    defaults.refresh.listRefreshMs === null ? "" : String(defaults.refresh.listRefreshMs),
  );
  const [backoffBaseMs, setBackoffBaseMs] = useState(
    defaults.refresh.pollBackoffBaseMs === null ? "" : String(defaults.refresh.pollBackoffBaseMs),
  );
  const [backoffMaxMs, setBackoffMaxMs] = useState(
    defaults.refresh.pollBackoffMaxMs === null ? "" : String(defaults.refresh.pollBackoffMaxMs),
  );
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  useEffect(() => {
    let alive = true;
    void Promise.all([
      readServerPreference<{ mode?: string }>("ui.theme"),
      readServerPreference<{ locale?: string }>("ui.locale"),
      readServerPreference<{ page_size?: number }>("ui.page_size"),
    ]).then(([theme, localePreference, page]) => {
      if (!alive) return;
      setOverrides({
        themeId: theme.ok && theme.value?.mode ? theme.value.mode : null,
        locale: localePreference.ok && localePreference.value?.locale ? localePreference.value.locale : null,
        pageSize: page.ok && page.value?.page_size ? page.value.page_size : null,
      });
    });
    return () => {
      alive = false;
    };
  }, []);

  const numberOrNull = (text: string): number | null => {
    const trimmed = text.trim();
    if (!trimmed) return null;
    const value = Number(trimmed);
    return Number.isFinite(value) ? value : null;
  };

  const edited: UiDefaults = {
    themeId: themeId.trim() ? themeId.trim() : null,
    locale: locale.trim() ? locale.trim() : null,
    pageSize: numberOrNull(pageSize),
    pagination: {
      defaultPageSize: numberOrNull(defaultPageSize),
      maxPageSize: numberOrNull(maxPageSize),
    },
    refresh: {
      listRefreshMs: numberOrNull(listRefreshMs),
      pollBackoffBaseMs: numberOrNull(backoffBaseMs),
      pollBackoffMaxMs: numberOrNull(backoffMaxMs),
    },
  };
  const problems = uiDefaultsProblems(edited);
  const effective = resolveUiDefaults(edited, overrides);
  const dirty = !configValuesEqual(uiDefaultsDocument(edited), uiDefaultsDocument(defaults));

  const save = async () => {
    if (entry === null || problems.length > 0 || saving || !dirty) return;
    setSaving(true);
    setError(null);
    setNotice(null);
    try {
      const next = await saveRuntimeConfigSection(
        "workspace_settings",
        mergeUiDefaults(entry.value, edited),
        entry.version,
      );
      setNotice("UI defaults saved.");
      onSaved(next);
    } catch (err) {
      setError(configSaveFailure(err));
    } finally {
      setSaving(false);
    }
  };

  return (
    <section className="rounded-xl border border-border/60 bg-card/40 p-3" data-panel="ui-defaults">
      <header className="flex flex-wrap items-center gap-2">
        <SlidersHorizontal className="size-3.5" />
        <h3 className="text-xs font-semibold">UI defaults</h3>
        <Badge tone={entry === null ? "amber" : "gray"}>
          {entry === null
            ? "workspace_settings not reported"
            : `workspace version ${entry.version ?? "not reported"}`}
        </Badge>
      </header>
      <p className="mt-0.5 text-xs text-muted-foreground">
        `[ui]` defaults apply to new sessions; a per-user override wins over them. Page size is
        bounded {UI_PAGE_SIZE_MIN}..{UI_PAGE_SIZE_MAX} and every refresh cadence is at least{" "}
        {UI_REFRESH_MIN_MS} ms.
      </p>

      <div className="mt-2 grid gap-2 sm:grid-cols-2 lg:grid-cols-3">
        <Field label="Theme id" hint={`one of ${UI_THEME_IDS.join(", ")}`}>
          <input
            className={inputCls}
            value={themeId}
            onChange={(event) => setThemeId(event.target.value)}
            placeholder="system"
            aria-label="ui theme id"
          />
        </Field>
        <Field label="Locale" hint="a BCP-47 tag such as en-US">
          <input
            className={inputCls}
            value={locale}
            onChange={(event) => setLocale(event.target.value)}
            placeholder="en"
            aria-label="ui locale"
          />
        </Field>
        <Field label="Page size" hint={`${UI_PAGE_SIZE_MIN}..${UI_PAGE_SIZE_MAX}`}>
          <input
            type="number"
            min={UI_PAGE_SIZE_MIN}
            max={UI_PAGE_SIZE_MAX}
            className={inputCls}
            value={pageSize}
            onChange={(event) => setPageSize(event.target.value)}
            aria-label="ui page size"
          />
        </Field>
        <Field label="Default page size" hint="[ui.pagination].default_page_size">
          <input
            type="number"
            min={UI_PAGE_SIZE_MIN}
            max={UI_PAGE_SIZE_MAX}
            className={inputCls}
            value={defaultPageSize}
            onChange={(event) => setDefaultPageSize(event.target.value)}
            aria-label="ui default page size"
          />
        </Field>
        <Field label="Max page size" hint="[ui.pagination].max_page_size">
          <input
            type="number"
            min={UI_PAGE_SIZE_MIN}
            max={UI_PAGE_SIZE_MAX}
            className={inputCls}
            value={maxPageSize}
            onChange={(event) => setMaxPageSize(event.target.value)}
            aria-label="ui max page size"
          />
        </Field>
        <Field label="List refresh (ms)" hint="[ui.refresh].list_refresh_ms, at least 1 s">
          <input
            type="number"
            min={UI_REFRESH_MIN_MS}
            className={inputCls}
            value={listRefreshMs}
            onChange={(event) => setListRefreshMs(event.target.value)}
            aria-label="ui list refresh"
          />
        </Field>
        <Field label="Poll backoff base (ms)" hint="[ui.refresh].poll_backoff_base_ms">
          <input
            type="number"
            min={UI_REFRESH_MIN_MS}
            className={inputCls}
            value={backoffBaseMs}
            onChange={(event) => setBackoffBaseMs(event.target.value)}
            aria-label="ui poll backoff base"
          />
        </Field>
        <Field label="Poll backoff max (ms)" hint="[ui.refresh].poll_backoff_max_ms">
          <input
            type="number"
            min={UI_REFRESH_MIN_MS}
            className={inputCls}
            value={backoffMaxMs}
            onChange={(event) => setBackoffMaxMs(event.target.value)}
            aria-label="ui poll backoff max"
          />
        </Field>
      </div>

      <p className="mt-2 text-xs text-muted-foreground">
        Effective for this user: theme{" "}
        <span className="font-medium text-foreground">{effective.themeId.value}</span> (
        {effective.themeId.source}), locale{" "}
        <span className="font-medium text-foreground">{effective.locale.value}</span> (
        {effective.locale.source}), page size{" "}
        <span className="font-medium text-foreground">{effective.pageSize.value}</span> (
        {effective.pageSize.source}).
      </p>

      {problems.length > 0 ? (
        <ul className="mt-2 space-y-0.5" role="alert">
          {problems.map((problem) => (
            <li key={`${problem.field}:${problem.message}`} className="text-xs text-destructive">
              {problem.field}: {problem.message}
            </li>
          ))}
        </ul>
      ) : null}

      <div className="mt-2 flex flex-wrap items-center gap-2">
        <Btn onClick={() => void save()} disabled={entry === null || problems.length > 0 || saving || !dirty}>
          {saving ? <Loader2 className="size-3.5 animate-spin" /> : <Save className="size-3.5" />}
          {saving ? "Saving" : "Save UI defaults"}
        </Btn>
        <span className={`text-xs ${dirty ? "text-agent-status-attention" : "text-muted-foreground"}`}>
          {entry === null
            ? "Nothing to save: the Gateway did not report workspace_settings"
            : dirty
              ? "Unsaved changes"
              : "In sync with the Gateway"}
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
  const [pendingRemove, setPendingRemove] = useState<string | null>(null);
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

  const removeKey = (ref: string) => {
    const id = providerId.trim();
    if (!id || removing !== null) return;
    setPendingRemove(ref);
  };

  const onConfirmRemoveKey = async () => {
    const ref = pendingRemove;
    const id = providerId.trim();
    if (!ref || !id) return;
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
      setPendingRemove(null);
    }
  };

  return (
    <section className="rounded-xl border border-border/60 bg-card/40 p-3" data-panel="provider-keys">
      <header className="flex items-center gap-1.5">
        <KeyRound className="size-3.5" />
        <h3 className="text-xs font-semibold">Provider keys</h3>
      </header>
      <p className="mt-0.5 text-xs text-muted-foreground">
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
        <p className="mt-2 text-xs italic text-muted-foreground">
          Load a provider to see its key references.
        </p>
      ) : null}

      {!error && keys !== null ? (
        keys.length === 0 ? (
          <p className="mt-2 text-xs italic text-muted-foreground">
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
                <span className="text-xs text-muted-foreground">
                  added: {row.addedAt ?? "not reported"}
                </span>
                <Btn
                  variant="danger"
                  className="!px-2 !py-1 text-xs"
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
      <p className="mt-1 text-xs text-muted-foreground">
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

      <ConfirmDialog
        open={pendingRemove !== null}
        title={`Remove provider key ${pendingRemove ?? ""}?`}
        description="This cannot be undone."
        confirmLabel="Remove"
        destructive
        onCancel={() => setPendingRemove(null)}
        onConfirm={onConfirmRemoveKey}
      />
    </section>
  );
}
