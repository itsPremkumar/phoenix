"use client";

/**
 * Runtime configuration.
 *
 * One editor per section from `GET /admin/config`, plus provider-key
 * management and a "reload from disk" control. The surface is navigated by
 * domain tabs (models/plugins, workspace/UI, security/limits, any extra
 * section the Gateway reports, provider keys); every panel stays mounted and
 * is only hidden when inactive, so an in-progress edit survives a tab switch.
 *
 * The rules the surface keeps:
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

import { Loader2, Plus, RefreshCw, Save, SlidersHorizontal, Trash2 } from "lucide-react";
import { useCallback, useEffect, useMemo, useState } from "react";
import {
  PageHeader,
  PageTabs,
  SettingsCard,
  SettingsRow,
  StateBoundary,
} from "@/components/patterns";
import { ConfirmDialog } from "@/components/primitives/overlays/ConfirmDialog";
import { SectionTabPanel } from "@/components/sections/SectionTabPanel";
import { Badge, Btn, Field, inputCls, Notice, UnavailableNotice } from "@/components/ui";
import { errMsg } from "@/lib/http";
import { readServerPreference } from "@/lib/preferences";
import {
  addProviderKey,
  configEditorText,
  configSaveFailure,
  configValuesEqual,
  deleteProviderKey,
  fetchRuntimeConfig,
  listProviderKeys,
  mergeUiDefaults,
  normalizeUiDefaults,
  type ProviderKeyRow,
  parseConfigEditorText,
  providerKeyStatusLabel,
  providerKeyStatusTone,
  type RuntimeConfigEntry,
  type RuntimeSectionRow,
  reloadRuntimeConfig,
  resolveUiDefaults,
  runtimeSection,
  runtimeSectionRows,
  sanitizeConfigValue,
  saveRuntimeConfigSection,
  UI_PAGE_SIZE_MAX,
  UI_PAGE_SIZE_MIN,
  UI_REFRESH_MIN_MS,
  UI_THEME_IDS,
  type UiDefaults,
  type UiOverrides,
  uiDefaultsDocument,
  uiDefaultsProblems,
} from "@/lib/runtime-config";
import { useAsyncRead } from "@/lib/use-async-read";

/* ── Domains ───────────────────────────────────────────────────────────── */

/** The page's real domains; every tab is one `role="tabpanel"` below. */
type RuntimeTab = "models" | "workspace" | "safety" | "other" | "keys";

const RUNTIME_TABS: ReadonlyArray<{ id: RuntimeTab; label: string }> = [
  { id: "models", label: "Models & plugins" },
  { id: "workspace", label: "Workspace & UI" },
  { id: "safety", label: "Security & limits" },
  { id: "other", label: "Other sections" },
  { id: "keys", label: "Provider keys" },
];

/** Canonical config sections grouped by the domain they configure. */
const MODELS_SECTION_IDS = ["model_catalog", "operator_selections", "plugin_enablement"] as const;
const WORKSPACE_SECTION_IDS = ["workspace_settings"] as const;
// `security` and `limits` are boot-config subsections, not runtime-config
// sections: the Gateway's `Section::ALL` has no such rows and PUT rejects
// them. The safety tab explains that instead of offering editors that cannot
// save.

/** The tab's label, shared by the tablist and its panel's accessible name. */
function tabLabel(id: RuntimeTab): string {
  return RUNTIME_TABS.find((tab) => tab.id === id)?.label ?? id;
}

function useRuntimeSaveFeedback(entry: RuntimeConfigEntry | null) {
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [applied, setApplied] = useState<boolean | null>(entry?.applied ?? null);
  const [serverNote, setServerNote] = useState<string | null>(entry?.note ?? null);
  return {
    saving,
    setSaving,
    error,
    setError,
    notice,
    setNotice,
    applied,
    setApplied,
    serverNote,
    setServerNote,
  };
}

/**
 * One rendered tab panel. `PageTabs` owns the tablist; the page owns the panel.
 *
 * Every panel stays mounted and is only hidden when inactive: the section
 * editors hold unsaved text, the `[ui]` form holds unsaved fields and the
 * provider-key card holds a loaded key list, and all of it must survive a tab
 * switch.
 */
export function RuntimeConfigSection() {
  const load = useCallback(() => fetchRuntimeConfig(), []);
  const { read, reload } = useAsyncRead({ load });
  const [savedEntries, setSavedEntries] = useState<Record<string, RuntimeConfigEntry>>({});
  const [reloadBusy, setReloadBusy] = useState(false);
  const [reloadError, setReloadError] = useState<string | null>(null);
  const [reloadNotice, setReloadNotice] = useState<string | null>(null);
  const [confirmReload, setConfirmReload] = useState(false);
  /** Section id → the editor holds text that a reload would discard. */
  const [unsavedSections, setUnsavedSections] = useState<Record<string, boolean>>({});
  const [tab, setTab] = useState<RuntimeTab>("models");

  const onDirtyChange = useCallback((id: string, unsaved: boolean) => {
    setUnsavedSections((current) =>
      current[id] === unsaved ? current : { ...current, [id]: unsaved },
    );
  }, []);
  const unsavedCount = Object.values(unsavedSections).filter(Boolean).length;

  const onSaved = useCallback((entry: RuntimeConfigEntry) => {
    setSavedEntries((current) => ({ ...current, [entry.section]: entry }));
  }, []);

  // The `[ui]` panel edits the same workspace_settings section the JSON editor
  // below owns, so it reads the editor's latest saved entry first.
  const configValue = read.state === "ok" ? read.value : null;
  const workspaceEntry = configValue
    ? (savedEntries["workspace_settings"] ?? runtimeSection(configValue, "workspace_settings"))
    : null;

  const rows = configValue ? runtimeSectionRows(configValue) : [];
  const rowsIn = (ids: readonly string[]) => rows.filter((row) => ids.includes(row.id));
  const groupedIds = new Set<string>([...MODELS_SECTION_IDS, ...WORKSPACE_SECTION_IDS]);
  const otherRows = rows.filter((row) => !groupedIds.has(row.id));

  const reloadFromDisk = async () => {
    if (reloadBusy) return;
    setReloadBusy(true);
    setReloadError(null);
    setReloadNotice(null);
    try {
      const result = await reloadRuntimeConfig();
      if (result.applied === false) {
        // The Gateway's own reason, verbatim.
        setReloadError(
          result.reason ??
            "The Gateway did not apply the reload and did not say why; the running configuration is unchanged.",
        );
        return;
      }
      setSavedEntries({});
      setUnsavedSections({});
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

  /** Narrow a `PageTabs` selection back to this page's own tab union. */
  const selectTab = (id: string) => {
    const next = RUNTIME_TABS.find((candidate) => candidate.id === id);
    if (next) setTab(next.id);
  };

  const sectionEditor = (row: RuntimeSectionRow) => {
    const entry = savedEntries[row.id] ?? row.entry;
    return (
      <SectionEditor
        key={`${row.id}:${entry?.version ?? "none"}:${entry?.updatedAt ?? "none"}`}
        sectionId={row.id}
        label={row.label}
        entry={entry}
        onSaved={onSaved}
        onDirtyChange={onDirtyChange}
      />
    );
  };

  return (
    <div className="workspace-section flex-1 min-h-0 overflow-y-auto w-full">
      <div className="mx-auto max-w-6xl space-y-4 px-4 py-5 sm:px-6">
        <PageHeader
          title="Runtime config"
          description="Edit the configuration the Gateway serves, rotate provider keys, or re-read the files on disk."
          leading={<SlidersHorizontal className="size-5 text-primary" />}
          actions={
            <Btn
              variant="ghost"
              onClick={() => {
                if (unsavedCount > 0) setConfirmReload(true);
                else void reloadFromDisk();
              }}
              disabled={reloadBusy}
            >
              {reloadBusy ? (
                <Loader2 className="size-3.5 animate-spin" />
              ) : (
                <RefreshCw className="size-3.5" />
              )}
              Reload from disk
            </Btn>
          }
          tabs={
            read.state === "ok" ? (
              <PageTabs
                aria-label="Runtime config domains"
                items={RUNTIME_TABS.map((entry) =>
                  entry.id === "other"
                    ? { id: entry.id, label: entry.label, count: otherRows.length }
                    : { id: entry.id, label: entry.label },
                )}
                value={tab}
                onChange={selectTab}
              />
            ) : undefined
          }
        />

        <p className="text-xs text-muted-foreground">
          Values are redacted by the server before they reach this page.
        </p>

        {reloadError ? <Notice tone="warn" message={reloadError} /> : null}
        {reloadNotice ? <Notice tone="neutral" message={reloadNotice} /> : null}

        {read.state === "loading" ? (
          <output className="flex items-center gap-1.5 text-sm text-muted-foreground">
            <Loader2 className="size-3.5 animate-spin" /> Loading runtime configuration…
          </output>
        ) : read.state === "error" ? (
          <UnavailableNotice
            what="the runtime configuration"
            reason={read.reason}
            onRetry={reload}
          />
        ) : (
          <>
            <SectionTabPanel
              label={tabLabel("models")}
              active={tab === "models"}
              className="space-y-4 focus-visible:outline-none"
            >
              {rowsIn(MODELS_SECTION_IDS).map(sectionEditor)}
            </SectionTabPanel>

            <SectionTabPanel
              label={tabLabel("workspace")}
              active={tab === "workspace"}
              className="space-y-4 focus-visible:outline-none"
            >
              {rowsIn(WORKSPACE_SECTION_IDS).map(sectionEditor)}
              <UiDefaultsCard
                key={`ui:${workspaceEntry?.version ?? "none"}:${workspaceEntry?.updatedAt ?? "none"}`}
                entry={workspaceEntry}
                onSaved={onSaved}
                onDirtyChange={onDirtyChange}
              />
            </SectionTabPanel>

            <SectionTabPanel
              label={tabLabel("safety")}
              active={tab === "safety"}
              className="space-y-4 focus-visible:outline-none"
            >
              <p className="text-xs italic text-muted-foreground" data-runtime-note="safety">
                Security and limits are not runtime-config sections: the Gateway stores no rows for
                them and rejects writes to those names. They are configured in the server
                configuration file, not here.
              </p>
            </SectionTabPanel>

            <SectionTabPanel
              label={tabLabel("other")}
              active={tab === "other"}
              className="space-y-4 focus-visible:outline-none"
            >
              {otherRows.length === 0 ? (
                <p className="text-xs italic text-muted-foreground">
                  The Gateway reported no sections outside the canonical list; anything it adds
                  appears here.
                </p>
              ) : (
                otherRows.map(sectionEditor)
              )}
            </SectionTabPanel>

            <SectionTabPanel
              label={tabLabel("keys")}
              active={tab === "keys"}
              className="space-y-4 focus-visible:outline-none"
            >
              <ProviderKeysCard />
            </SectionTabPanel>
          </>
        )}

        <ConfirmDialog
          open={confirmReload}
          onCancel={() => setConfirmReload(false)}
          onConfirm={() => {
            setConfirmReload(false);
            void reloadFromDisk();
          }}
          title="Reload from disk and discard unsaved edits?"
          description={`${unsavedCount} editor${unsavedCount === 1 ? "" : "s"} hold text that is not saved to the Gateway. Reloading re-reads every section from disk and discards that text.`}
          confirmLabel="Discard and reload"
          destructive
        />
      </div>
    </div>
  );
}

/* ── One section editor ─────────────────────────────────────────────────── */

function SectionEditor({
  sectionId,
  label,
  entry,
  onSaved,
  onDirtyChange,
}: {
  sectionId: string;
  label: string;
  entry: RuntimeConfigEntry | null;
  onSaved: (entry: RuntimeConfigEntry) => void;
  onDirtyChange?: ((sectionId: string, unsaved: boolean) => void) | undefined;
}) {
  const [text, setText] = useState(() => (entry?.hasValue ? configEditorText(entry.value) : ""));
  const [baseline, setBaseline] = useState<unknown>(entry?.hasValue ? entry.value : undefined);
  const [version, setVersion] = useState<number | null>(entry?.version ?? null);
  const {
    saving,
    setSaving,
    error,
    setError,
    notice,
    setNotice,
    applied,
    setApplied,
    serverNote,
    setServerNote,
  } = useRuntimeSaveFeedback(entry);
  // The Gateway's verdict on the last write: `false` means stored but not
  // live, and the note is its own explanation, rendered verbatim.

  const parsed = useMemo(() => parseConfigEditorText(text), [text]);
  const dirty = parsed.ok && entry?.hasValue === true && !configValuesEqual(parsed.value, baseline);
  // Invalid JSON is still text the operator wrote and a reload would discard.
  const unsaved =
    entry?.hasValue === true && (parsed.ok ? !configValuesEqual(parsed.value, baseline) : true);

  useEffect(() => {
    onDirtyChange?.(sectionId, unsaved);
    return () => onDirtyChange?.(sectionId, false);
  }, [onDirtyChange, sectionId, unsaved]);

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
      setApplied(next.applied);
      setServerNote(next.note);
      // A stored-but-not-live write is not "Saved." in the sense the operator
      // cares about; the status line below carries the Gateway's note.
      setNotice(next.applied === false ? null : "Saved.");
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
          The Gateway did not report this section, so there is nothing to edit here. This page edits
          sections the Gateway already stores; it does not create them.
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
        <span className="text-xs text-muted-foreground">
          source: {entry.source ?? "not reported"}
        </span>
        <span className="text-xs text-muted-foreground">
          updated: {entry.updatedAt ?? "not reported"}
        </span>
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
                // The verdict belonged to the previous text.
                setApplied(null);
                setServerNote(null);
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
              {saving ? (
                <Loader2 className="size-3.5 animate-spin" />
              ) : (
                <Save className="size-3.5" />
              )}
              {saving ? "Saving" : "Save section"}
            </Btn>
            <span
              className={`text-xs ${
                !parsed.ok
                  ? "text-destructive"
                  : dirty || applied === false
                    ? "text-agent-status-attention"
                    : "text-muted-foreground"
              }`}
              data-save-status={
                !parsed.ok ? "invalid" : dirty ? "dirty" : applied === false ? "stored" : "synced"
              }
            >
              {!parsed.ok
                ? "Invalid JSON — this text is not saved"
                : dirty
                  ? "Unsaved changes"
                  : applied === false
                    ? `Stored, not applied: ${serverNote ?? "the Gateway did not report why"}`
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
  onDirtyChange,
}: {
  entry: RuntimeConfigEntry | null;
  onSaved: (entry: RuntimeConfigEntry) => void;
  onDirtyChange?: ((sectionId: string, unsaved: boolean) => void) | undefined;
}) {
  const defaults = useMemo(() => normalizeUiDefaults(entry?.value), [entry?.value]);
  const [overrides, setOverrides] = useState<UiOverrides>({});
  const [themeId, setThemeId] = useState(defaults.themeId ?? "");
  const [locale, setLocale] = useState(defaults.locale ?? "");
  const [pageSize, setPageSize] = useState(
    defaults.pageSize === null ? "" : String(defaults.pageSize),
  );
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
  const {
    saving,
    setSaving,
    error,
    setError,
    notice,
    setNotice,
    applied,
    setApplied,
    serverNote,
    setServerNote,
  } = useRuntimeSaveFeedback(entry);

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
        locale:
          localePreference.ok && localePreference.value?.locale
            ? localePreference.value.locale
            : null,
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

  // The card's fields compared as raw text: `dirty` round-trips through
  // normalisation, so unparsable input that normalises to the default would
  // otherwise look untouched even though a reload would discard it.
  const fieldsChanged =
    themeId !== (defaults.themeId ?? "") ||
    locale !== (defaults.locale ?? "") ||
    pageSize !== (defaults.pageSize === null ? "" : String(defaults.pageSize)) ||
    defaultPageSize !==
      (defaults.pagination.defaultPageSize === null
        ? ""
        : String(defaults.pagination.defaultPageSize)) ||
    maxPageSize !==
      (defaults.pagination.maxPageSize === null ? "" : String(defaults.pagination.maxPageSize)) ||
    listRefreshMs !==
      (defaults.refresh.listRefreshMs === null ? "" : String(defaults.refresh.listRefreshMs)) ||
    backoffBaseMs !==
      (defaults.refresh.pollBackoffBaseMs === null
        ? ""
        : String(defaults.refresh.pollBackoffBaseMs)) ||
    backoffMaxMs !==
      (defaults.refresh.pollBackoffMaxMs === null ? "" : String(defaults.refresh.pollBackoffMaxMs));
  const unsaved = entry !== null && (fieldsChanged || dirty || problems.length > 0);

  useEffect(() => {
    onDirtyChange?.("ui-defaults", unsaved);
    return () => onDirtyChange?.("ui-defaults", false);
  }, [onDirtyChange, unsaved]);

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
      setNotice(
        next.applied === false
          ? `Stored, not applied: ${next.note ?? "the Gateway did not report why"}`
          : "UI defaults saved.",
      );
      setApplied(next.applied);
      setServerNote(next.note);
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
        <Btn
          onClick={() => void save()}
          disabled={entry === null || problems.length > 0 || saving || !dirty}
        >
          {saving ? <Loader2 className="size-3.5 animate-spin" /> : <Save className="size-3.5" />}
          {saving ? "Saving" : "Save UI defaults"}
        </Btn>
        <span
          className={`text-xs ${dirty || applied === false ? "text-agent-status-attention" : "text-muted-foreground"}`}
        >
          {entry === null
            ? "Nothing to save: the Gateway did not report workspace_settings"
            : dirty
              ? "Unsaved changes"
              : applied === false
                ? `Stored, not applied: ${serverNote ?? "the Gateway did not report why"}`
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
  // The row a Remove click belongs to, captured WITH its provider: the provider
  // field may be edited after a list is displayed, and the displayed list (not
  // the text field) is what the key ref belongs to.
  const [pendingRemove, setPendingRemove] = useState<{ provider: string; ref: string } | null>(
    null,
  );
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
    // The rows on screen were loaded for `loadedFor`; the provider input may
    // have been edited since. Deleting against the input text removed another
    // provider's key.
    if (!loadedFor || removing !== null) return;
    setPendingRemove({ provider: loadedFor, ref });
  };

  const onConfirmRemoveKey = async () => {
    if (!pendingRemove) return;
    const { provider: id, ref } = pendingRemove;
    setRemoving(ref);
    setActionError(null);
    setNotice(null);
    try {
      const removed = await deleteProviderKey(id, ref);
      if (removed === true) {
        setNotice(`Key ${ref} removed from ${id}.`);
        await refreshKeys(id);
      } else if (removed === false) {
        setActionError(`The Gateway did not remove key ${ref} from ${id}.`);
      } else {
        setActionError(
          `The Gateway did not report whether key ${ref} was removed from ${id}; reload the list to check.`,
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
    <SettingsCard
      title="Provider keys"
      description="The server returns references and status only. A new key is write-only: it is sent once and never shown again."
    >
      <SettingsRow label="Provider" description="Load the key references for one provider.">
        <div className="flex flex-wrap items-center gap-1.5">
          <input
            className={`${inputCls} w-44`}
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
      </SettingsRow>

      {error ? (
        <div className="py-3">
          <UnavailableNotice
            what={`keys for ${loadedFor ?? (providerId.trim() || "this provider")}`}
            reason={error}
            onRetry={() => void loadKeys(providerId)}
            retrying={loading}
          />
        </div>
      ) : keys === null && !loading ? (
        <p className="py-3 text-xs italic text-muted-foreground">
          Load a provider to see its key references.
        </p>
      ) : (
        <div className="py-3">
          <StateBoundary
            loading={loading}
            empty={keys !== null && keys.length === 0}
            emptyState={
              <p className="text-xs italic text-muted-foreground">
                The Gateway reported no keys for {loadedFor}.
              </p>
            }
          >
            <ul className="space-y-1">
              {keys?.map((row) => (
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
                    onClick={() => removeKey(row.ref)}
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
          </StateBoundary>
        </div>
      )}

      <SettingsRow
        label="New key"
        description="The input clears as soon as you submit. The value is never stored in this page and is never shown again."
      >
        <div className="flex flex-wrap items-center gap-1.5">
          <input
            type="password"
            autoComplete="new-password"
            spellCheck={false}
            className={`${inputCls} w-44`}
            value={keyInput}
            onChange={(event) => setKeyInput(event.target.value)}
            placeholder="new provider key (write-only)"
            aria-label="new provider key"
          />
          <Btn onClick={() => void addKey()} disabled={adding || !providerId.trim() || !keyInput}>
            {adding ? <Loader2 className="size-3.5 animate-spin" /> : <Plus className="size-3.5" />}
            Add key
          </Btn>
        </div>
      </SettingsRow>

      {actionError ? (
        <div className="py-3">
          <Notice tone="warn" message={actionError} />
        </div>
      ) : null}
      {notice ? (
        <div className="py-3">
          <Notice message={notice} />
        </div>
      ) : null}

      <ConfirmDialog
        open={pendingRemove !== null}
        title={`Remove provider key ${pendingRemove?.ref ?? ""} from ${pendingRemove?.provider ?? "this provider"}?`}
        description={`The key belongs to ${pendingRemove?.provider ?? "the displayed provider"}, the provider whose list is shown. This cannot be undone.`}
        confirmLabel="Remove"
        destructive
        onCancel={() => setPendingRemove(null)}
        onConfirm={onConfirmRemoveKey}
      />
    </SettingsCard>
  );
}
