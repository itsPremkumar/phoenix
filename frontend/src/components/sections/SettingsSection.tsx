"use client";

import {
  CheckCircle2,
  Cpu,
  ExternalLink,
  Eye,
  EyeOff,
  Layers,
  RefreshCw,
  Search,
  Server,
  Settings,
  Sparkles,
  Terminal,
  Trash2,
  Zap,
} from "lucide-react";

import { useCallback, useEffect, useId, useRef, useState } from "react";
import { ModelCapabilityBadges } from "@/components/ModelCapabilityBadges";
import { ConfirmDialog } from "@/components/primitives/overlays/ConfirmDialog";
import { ContextWindowsPanel } from "@/components/sections/ContextWindowsPanel";
import { SectionTabPanel } from "@/components/sections/SectionTabPanel";
import {
  BUILTIN_FREE_MODELS,
  configureProviderCredentials,
  fetchAvailableModels,
  fetchProvidersCatalog,
  type LLMProviderCatalogItem,
  probeFreeModels,
} from "@/lib/api";
import { suggestionsEnabled } from "@/lib/assist";
import { clearLocalStore } from "@/lib/history-store";
import { modelCapabilities } from "@/lib/model-capabilities";
import { currentOperatorIdentity, writeOperatorName } from "@/lib/operator";
import { endpoints, lmStudioBaseUrl, ollamaBaseUrl, vllmBaseUrl } from "@/lib/phoenix/endpoints";
import { readServerPreference, writeServerPreference } from "@/lib/preferences";
import { FALLBACK_LABELS, modelEffortLadder } from "@/lib/reasoning-effort";
import { type Probe, probeAll } from "@/lib/system";
import { applyDensity, applyThemeMode, isThemeMode } from "@/lib/theme";
import {
  type EvolutionIdentity,
  type FeatureFlags,
  fetchEvolutionIdentity,
  fetchFeatures,
  fetchOpsVersion,
} from "@/lib/workspace";
import type { AIModel } from "@/types/chat";

/**
 * Display label per rung. Server-declared labels reach the composer through
 * `GET /api/models`; this static table is the settings-page fallback for the
 * same vocabulary, so a rung is never rendered as a raw wire string when the
 * human name is known.
 */
const EFFORT_LABELS = FALLBACK_LABELS;

/**
 * Capabilities for one entry, memo-free because the resolver is pure and the
 * card list is short. `discovered` is `null` here: the live per-provider catalog
 * is a separate, opt-in read (`GET /api/models/discovery`), and a failed or
 * absent read must degrade detail without inventing any.
 */
const capabilitiesOf = (model: AIModel) => modelCapabilities(model, null);

/** The declared effort ladder for a model entry, normalized. */
const effortLadderOf = (model: AIModel): string[] => modelEffortLadder(model);

import {
  PageHeader,
  PageTabs,
  SettingsCard,
  SettingsRow,
  StateBoundary,
} from "@/components/patterns";
import {
  Badge,
  Btn,
  CapabilityBadge,
  configuredText,
  EmptyState,
  ErrorBox,
  inputCls,
  NOT_REPORTED,
  Notice,
  PageCrumb,
  reportedText,
  SelectableCard,
  SelectableGroup,
  SkeletonList,
} from "@/components/ui";
import { optStr } from "@/lib/api-envelope";
import { branding } from "@/lib/branding";
import {
  checkForEvolutionUpdate,
  type EvolutionUpdateState,
  getEvolutionUpdateState,
  requestEvolutionUpdate,
} from "@/lib/evolution";
import { errMsg } from "@/lib/http";
import { fetchIntegrationHealth, type IntegrationHealth } from "@/lib/integration";
import { type CapabilitiesReport, getCapabilities } from "@/lib/multimodal";
import { useAsyncRead } from "@/lib/use-async-read";

// NOTE: there is deliberately no hardcoded provider-catalog fallback here.
//
// This list used to be a hand-copy of the backend's provider catalog, which made
// it a second source of truth that silently drifted: it advertised
// `union-alpha` with thinking support while the backend declared
// `supports_thinking: false`, so the UI offered a control the factory rejects.
// The catalog is now served from the backend's config.yaml over
// `GET /api/models/providers`. A failed read renders as unavailable rather than
// silently substituting a stale list.

/** The settings domains, in navigation order. Every baseline tab id is kept so `initialTab` callers (the composer opens "models") still resolve. */
const SETTINGS_TABS = [
  { id: "general", label: "General" },
  { id: "appearance", label: "Appearance" },
  { id: "models", label: "Models" },
  { id: "providers", label: "Providers & Keys" },
  { id: "connectivity", label: "Connectivity" },
  { id: "diagnostics", label: "Diagnostics" },
] as const;

type SettingsTabId = (typeof SETTINGS_TABS)[number]["id"];

function settingsTabLabel(id: SettingsTabId): string {
  return SETTINGS_TABS.find((tab) => tab.id === id)?.label ?? id;
}

const MODEL_FILTERS = [
  { id: "all", label: "All" },
  { id: "keyless", label: "✨ Keyless Free" },
  { id: "quota", label: "🎁 Free Quota" },
  { id: "paid", label: "🚀 Standard" },
] as const;

type ModelFilter = (typeof MODEL_FILTERS)[number]["id"];

const PROVIDER_FILTERS = [
  { id: "all", label: "All" },
  { id: "recurring_free", label: "🎁 Free Quota ($0)" },
  { id: "free_gateway", label: "🌐 Gateways" },
  { id: "trial_credits", label: "🎟️ Credits" },
  { id: "keyless_free", label: "✨ Keyless Free" },
  { id: "paid", label: "🚀 Frontier" },
] as const;

type ProviderFilter = (typeof PROVIDER_FILTERS)[number]["id"];

/** Observed probe-status badge styling for the Voice & Speakers engine matrix. */
function probeBadge(status: string): string {
  if (status === "available")
    return "bg-agent-status-online/10 text-agent-status-online border-agent-status-online/30";
  if (status === "not_configured")
    return "bg-agent-status-attention/10 text-agent-status-attention border-agent-status-attention/30";
  if (status === "not_installed")
    return "bg-agent-status-error/10 text-agent-status-error border-agent-status-error/30";
  if (status === "probe_failed")
    return "bg-agent-status-error/10 text-agent-status-error border-agent-status-error/30";
  return "bg-muted text-muted-foreground border-border";
}

/**
 * The `err?.message || fallback` wording the provider actions used, with the
 * thrown value narrowed from `any` instead of trusted: a non-empty string
 * message wins, anything else keeps the action's own sentence.
 */
function actionFailureText(err: unknown, fallback: string): string {
  if (typeof err === "object" && err !== null && "message" in err) {
    const message = err.message;
    if (typeof message === "string" && message.length > 0) return message;
  }
  return fallback;
}

/**
 * A reported boolean as yes/no, or the not-reported marker when the server
 * omitted it. `false` is a measurement ("no"); `null`/absent is not.
 */
function yesNo(value: boolean | null | undefined): string {
  if (value === null || value === undefined) return NOT_REPORTED;
  return value ? "yes" : "no";
}

interface SettingsSectionProps {
  initialTab?: SettingsTabId;
  currentModel?: string;
  onModelChange?: (modelId: string) => void;
  onModelsUpdated?: () => Promise<void> | void;
  onOpenView?: (viewId: string) => void;
}

export function SettingsSection({
  initialTab = "general",
  currentModel = "default",
  onModelChange,
  onModelsUpdated,
  onOpenView,
}: SettingsSectionProps) {
  const [activeTab, setActiveTab] = useState<SettingsTabId>(initialTab);
  const customModelIdField = useId();
  const customDisplayNameField = useId();
  const customBaseUrlField = useId();
  const customApiKeyField = useId();

  // A prop-driven switch lands on its tab during render (React's documented
  // replacement for a sync effect) instead of after a commit.
  const [syncedInitialTab, setSyncedInitialTab] = useState(initialTab);
  if (syncedInitialTab !== initialTab) {
    setSyncedInitialTab(initialTab);
    if (initialTab) setActiveTab(initialTab);
  }

  // Models & Providers state
  const [models, setModels] = useState<AIModel[]>(BUILTIN_FREE_MODELS);
  // True when the model catalog could not be read. The grid then still shows
  // the builtin entries, but they are labelled as builtins - never painted as
  // the Gateway's catalog.
  const [modelsUnavailable, setModelsUnavailable] = useState<boolean>(false);
  const [providersCatalog, setProvidersCatalog] = useState<LLMProviderCatalogItem[]>([]);
  // True when the provider catalog could not be read. An empty catalog with this
  // set is a failed request, not "no providers configured" - the two must never
  // look the same.
  const [providersCatalogUnavailable, setProvidersCatalogUnavailable] = useState<boolean>(false);
  const [selectedModel, setSelectedModel] = useState<string>(currentModel);
  const [modelsLoading, setModelsLoading] = useState(true);
  const [modelFilter, setModelFilter] = useState<ModelFilter>("all");
  const [modelSearch, setModelSearch] = useState("");
  const [providerFilter, setProviderFilter] = useState<ProviderFilter>("all");
  const [keyInputs, setKeyInputs] = useState<Record<string, string>>({});
  const [showSecrets, setShowSecrets] = useState<Record<string, boolean>>({});
  const [savingProvider, setSavingProvider] = useState<string | null>(null);
  const [probingFree, setProbingFree] = useState(false);
  const [probeSummary, setProbeSummary] = useState<string | null>(null);

  // Custom model state
  const [customModelId, setCustomModelId] = useState("");
  const [customDisplayName, setCustomDisplayName] = useState("");
  const [customBaseUrl, setCustomBaseUrl] = useState(ollamaBaseUrl());
  const [customApiKey, setCustomApiKey] = useState("");
  const [savingCustom, setSavingCustom] = useState(false);

  // Same render-time sync for the model the composer reports.
  const [syncedCurrentModel, setSyncedCurrentModel] = useState(currentModel);
  if (syncedCurrentModel !== currentModel) {
    setSyncedCurrentModel(currentModel);
    if (currentModel) setSelectedModel(currentModel);
  }

  // Voice & Speakers: observed multimodal capabilities.

  // `toReason` preserves this read's original inline-ternary wording exactly
  // (the hook's `errMsg` default would change the non-Error text).
  const { read: voiceReportRead, reload: reloadVoiceReport } = useAsyncRead<CapabilitiesReport>({
    load: getCapabilities,
    toReason: (err) => (err instanceof Error ? err.message : String(err)),
  });
  const voiceReport = voiceReportRead.state === "ok" ? voiceReportRead.value : null;
  const voiceReportError = voiceReportRead.state === "error" ? voiceReportRead.reason : null;
  const wake = voiceReport?.voice.wake_word;

  // System & connectivity state
  const [probes, setProbes] = useState<Probe[]>([]);
  const [probing, setProbing] = useState(true);
  // True only when the probe request itself failed - the UI must never render
  // a fabricated "0/0 subsystems online" for a failed check.
  const [probesUnavailable, setProbesUnavailable] = useState<boolean>(false);
  const [opsVersion, setOpsVersion] = useState<string>("unknown");
  const [identity, setIdentity] = useState<EvolutionIdentity | null>(null);
  const [updateDetails, setUpdateDetails] = useState<EvolutionUpdateState | null>(null);
  const [updateBusy, setUpdateBusy] = useState(false);
  const [confirmingUpdate, setConfirmingUpdate] = useState(false);
  const [features, setFeatures] = useState<FeatureFlags | null>(null);
  const [integrationHealth, setIntegrationHealth] = useState<IntegrationHealth | null>(null);

  // Appearance & Preferences (persisted in localStorage).
  // Initial "system": the system-preference default wins until the mount
  // effect below loads an explicit user choice — never a phantom "dark".
  const [themeMode, setThemeMode] = useState<string>("system");
  /**
   * The Gateway's real follow-up-suggestions setting: `true`, `false`, or
   * `null` when the read failed.
   *
   * This replaces a localStorage flag that nothing read, so the old checkbox
   * reported a change with no effect. `null` renders as "Unknown" rather than
   * as "off", because a failed read is not a measurement.
   */
  const [suggestionsState, setSuggestionsState] = useState<boolean | null>(null);
  /** The name field's draft text. Empty means "stay anonymous". */
  const [operatorDraft, setOperatorDraft] = useState<string>(
    () => currentOperatorIdentity().name ?? "",
  );
  // What the greeting actually uses: the SAVED identity, never the draft. It is
  // read during render because `writeOperatorName` updates the cache and the
  // save/clear handlers re-render, so the preview can never show a name that
  // was only typed.
  const savedOperatorName = currentOperatorIdentity().name;

  /**
   * Persist the operator's own name.
   *
   * `writeOperatorName` reports whether the write actually landed, so a
   * blocked localStorage is disclosed rather than being reported as a success
   * the operator will never see reflected.
   */
  const saveOperatorName = async () => {
    const requested = operatorDraft;
    setActionError(null);
    const ok = await writeOperatorName(requested);
    if (!ok) {
      setOperatorDraft(currentOperatorIdentity().name ?? "");
      setActionError("Your name was not saved — the backend did not confirm the write.");
      return;
    }
    setOperatorDraft(currentOperatorIdentity().name ?? "");
    flash(requested.trim() ? "Name saved." : "Name cleared.");
  };

  const clearOperatorName = async () => {
    setActionError(null);
    const ok = await writeOperatorName(null);
    setOperatorDraft(currentOperatorIdentity().name ?? "");
    if (ok) flash("Name cleared.");
    else setActionError("Your name was not cleared — the backend did not confirm the write.");
  };
  const [compactDensity, setCompactDensity] = useState<boolean>(false);

  const [notice, setNotice] = useState<string | null>(null);
  // A failed one-off action (a save, a clear) is not a failed read: it gets its
  // own ErrorBox without a retry that would re-read the whole page. It is never
  // flashed through `notice`, which is success-toned.
  const [actionError, setActionError] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  // Owned timer: a newer notice cancels the older one, and unmount cancels
  // both so no setState lands on a removed tree.
  const noticeTimerRef = useRef<number | null>(null);
  useEffect(
    () => () => {
      if (noticeTimerRef.current !== null) window.clearTimeout(noticeTimerRef.current);
    },
    [],
  );

  const flash = (msg: string) => {
    // A new message supersedes an older action failure; the ErrorBox never
    // outlives the next thing the operator did.
    setActionError(null);
    if (noticeTimerRef.current !== null) window.clearTimeout(noticeTimerRef.current);
    setNotice(msg);
    noticeTimerRef.current = window.setTimeout(() => {
      noticeTimerRef.current = null;
      setNotice(null);
    }, 4000);
  };

  // Load preferences from SurrealDB (`/api/preferences/*`). Reads are tri-state:
  // a failed read keeps the current UI and names the reason instead of silently
  // resetting theme, density or model to a default nobody chose.
  useEffect(() => {
    void Promise.all([
      readServerPreference<{ mode?: string }>("ui.theme"),
      readServerPreference<{ density?: string }>("ui.density"),
      readServerPreference<{ selected_model?: string | null }>("composer.model"),
    ]).then(([theme, density, model]) => {
      const reasons: string[] = [];
      if (theme.ok && theme.value?.mode && isThemeMode(theme.value.mode)) {
        setThemeMode(theme.value.mode);
      } else if (!theme.ok) reasons.push(`theme: ${theme.reason}`);
      if (density.ok && density.value?.density) {
        const compact = density.value.density === "compact";
        setCompactDensity(compact);
        // The checkbox used to flip while the layout stayed comfortable; apply
        // the persisted density on load too.
        applyDensity(compact ? "compact" : "comfortable");
      } else if (!density.ok) reasons.push(`density: ${density.reason}`);
      if (model.ok && model.value?.selected_model) {
        setSelectedModel(model.value.selected_model);
      } else if (!model.ok) reasons.push(`model: ${model.reason}`);
      if (reasons.length > 0)
        setError(`Could not read preferences (${reasons.join("; ")}). Current settings kept.`);
    });
  }, []);

  // Ask the Gateway for the real follow-up-suggestions setting. A failure
  // resolves to null and renders as "Unknown" - never as "off".
  useEffect(() => {
    let live = true;
    suggestionsEnabled()
      .then((value) => {
        if (live) setSuggestionsState(value);
      })
      .catch(() => {
        if (live) setSuggestionsState(null);
      });
    return () => {
      live = false;
    };
  }, []);

  const handleThemeChange = async (mode: string) => {
    const nextMode = isThemeMode(mode) ? mode : "system";
    const previous = themeMode;
    setActionError(null);
    setThemeMode(nextMode);
    applyThemeMode(nextMode);
    if (typeof window !== "undefined") {
      window.dispatchEvent(
        new CustomEvent("phoenix:theme-changed", { detail: { mode: nextMode } }),
      );
    }
    try {
      await writeServerPreference("ui.theme", { mode: nextMode }, () => {
        setThemeMode(previous);
        applyThemeMode(isThemeMode(previous) ? previous : "system");
        window.dispatchEvent(
          new CustomEvent("phoenix:theme-changed", { detail: { mode: previous } }),
        );
      });
      flash(
        `Theme switched to ${nextMode === "system" ? "System (match OS)" : `${nextMode} mode`}.`,
      );
    } catch {
      setActionError(`Theme could not be saved. Kept ${previous}.`);
    }
  };

  const handleDensityChange = async (compact: boolean) => {
    const previous = compactDensity;
    setActionError(null);
    setCompactDensity(compact);
    const mode = compact ? "compact" : "comfortable";
    applyDensity(mode);
    try {
      await writeServerPreference("ui.density", { density: mode }, () => {
        setCompactDensity(previous);
        applyDensity(previous ? "compact" : "comfortable");
      });
      if (typeof window !== "undefined") {
        window.dispatchEvent(new CustomEvent("phoenix:density-changed", { detail: { mode } }));
      }
      flash(`Interface density set to ${compact ? "Compact" : "Comfortable"}.`);
    } catch {
      setActionError(`Density could not be saved. Kept ${previous ? "Compact" : "Comfortable"}.`);
    }
  };

  /** Optimistically select a model, then confirm it; roll back on rejection. */
  const selectModel = async (id: string, label: string) => {
    const previous = selectedModel;
    setActionError(null);
    setSelectedModel(id);
    onModelChange?.(id);
    try {
      await writeServerPreference("composer.model", { selected_model: id }, () => {
        setSelectedModel(previous);
        onModelChange?.(previous);
      });
      flash(`Switched active model to ${label}.`);
    } catch {
      setActionError(`Model change could not be saved. Kept ${previous}.`);
    }
  };

  const loadData = useCallback(async () => {
    setProbing(true);
    setError(null);
    setProbesUnavailable(false);
    // One read failing must not blank the seven that answered. Each promise is
    // settled on its own, and each panel keeps its own state: a rejected model
    // catalog used to reject the single Promise.all, which painted the header
    // "Offline / Unreachable" and every subsystem "unavailable" while the
    // provider and model reads had in fact succeeded.
    const [mList, pCat, pResult, v, f, ih, id, updateState] = await Promise.allSettled([
      fetchAvailableModels(),
      // The provider catalog is served from the backend's config.yaml; a
      // hand-copied fallback in the browser is a second source of truth that
      // drifts. A failed read is reported as unavailable rather than rendered
      // as "no providers".
      fetchProvidersCatalog(),
      probeAll(),
      fetchOpsVersion(),
      fetchFeatures(),
      fetchIntegrationHealth(),
      fetchEvolutionIdentity(),
      getEvolutionUpdateState(),
    ]);
    if (mList.status === "fulfilled") {
      setModels(mList.value.length > 0 ? mList.value : BUILTIN_FREE_MODELS);
      setModelsUnavailable(false);
    } else {
      // Keep whatever was listed; the failure is named beside the grid instead
      // of the read being swallowed into a fallback list.
      setModelsUnavailable(true);
    }
    if (pCat.status === "fulfilled") {
      setProvidersCatalog(pCat.value);
      setProvidersCatalogUnavailable(false);
    } else {
      setProvidersCatalog([]);
      setProvidersCatalogUnavailable(true);
    }
    if (pResult.status === "fulfilled") {
      setProbes(pResult.value);
      setProbesUnavailable(false);
    } else {
      setProbes([]);
      setProbesUnavailable(true);
    }
    setOpsVersion(v.status === "fulfilled" ? v.value : "unknown");
    setFeatures(f.status === "fulfilled" ? f.value : null);
    setIntegrationHealth(ih.status === "fulfilled" ? ih.value : null);
    setIdentity(id.status === "fulfilled" ? id.value : null);
    setUpdateDetails(updateState.status === "fulfilled" ? updateState.value : null);
    setProbing(false);
    setModelsLoading(false);
  }, []);

  const handleUpdateCheck = async () => {
    setUpdateBusy(true);
    setError(null);
    try {
      const result = await checkForEvolutionUpdate();
      setNotice(
        result.state === "UPDATE_AVAILABLE"
          ? `Update ${result.latestTag ?? ""} is available and awaiting an explicit apply.`
          : `Update check: ${result.state}${result.error ? ` — ${result.error}` : ""}`,
      );
      await loadData();
    } catch (err) {
      setError(errMsg(err));
    } finally {
      setUpdateBusy(false);
    }
  };

  const applyUpdate = async () => {
    setUpdateBusy(true);
    setError(null);
    try {
      // ``true`` confirms an attended manual handoff only; the server still
      // enforces canApply, clean-worktree, fast-forward, and health checks.
      const result = await requestEvolutionUpdate(true);
      setUpdateDetails((current) =>
        current ? { ...current, state: "APPLY_REQUESTED", canApply: false } : current,
      );
      setNotice(
        `Update transaction ${optStr(result["transaction_id"]) ?? ""} queued; Phoenix will restart and verify it.`,
      );
    } catch (err) {
      setError(errMsg(err));
    } finally {
      setUpdateBusy(false);
    }
  };

  const handleUpdateApply = () => {
    setConfirmingUpdate(true);
  };

  useEffect(() => {
    // External reads: the loader updates state only after the API answers.
    void (async () => {
      await loadData();
    })();
  }, [loadData]);

  const gatewayProbe = probes.find((p) => p.key === "gateway");
  const isOnline = Boolean(gatewayProbe?.ok);
  const onlineCount = probes.filter((p) => p.ok === true).length;
  const updateState = updateDetails?.state ?? identity?.updateState ?? "unknown";
  const updateCanApply = updateDetails?.canApply === true;
  const updateReason = typeof updateDetails?.reason === "string" ? updateDetails.reason : "";
  const updateTarget =
    updateDetails?.availableVersion ?? updateDetails?.latestTag ?? "the verified update";
  const updateBadgeTone =
    updateState === "UPDATE_AVAILABLE"
      ? "amber"
      : updateState === "UP_TO_DATE"
        ? "green"
        : updateState === "CHECK_FAILED" || updateState === "RECOVERY_REQUIRED"
          ? "red"
          : "gray";

  // Before the first probe lands there is no measurement, so the header says
  // "checking" instead of painting a red "Offline" verdict the server never made.
  const gatewayTone =
    probing && probes.length === 0
      ? "gray"
      : probesUnavailable
        ? "gray"
        : isOnline
          ? "green"
          : "red";
  const gatewayLabel =
    probing && probes.length === 0
      ? "Checking…"
      : probesUnavailable
        ? "Subsystem status unavailable"
        : isOnline
          ? "Connected (HTTP 200)"
          : "Offline / Unreachable";

  const selectTab = (id: string) => {
    const next = SETTINGS_TABS.find((tab) => tab.id === id);
    if (next) setActiveTab(next.id);
  };

  // `count` is only attached when it is a real number: a present-but-undefined
  // property is rejected by `exactOptionalPropertyTypes`, and a null count
  // renders nothing anyway.
  const tabItems = SETTINGS_TABS.map((tab) => {
    // A count is a measurement: it is omitted while the read is in flight and
    // when it failed, because an unreadable catalog is not a catalog of zero.
    const count =
      tab.id === "models" && !modelsLoading && !modelsUnavailable
        ? models.length
        : tab.id === "providers" && !providersCatalogUnavailable
          ? providersCatalog.length
          : null;
    return count === null
      ? { id: tab.id, label: tab.label }
      : { id: tab.id, label: tab.label, count };
  });

  const filteredProviders = providersCatalog.filter((prov) => {
    if (providerFilter === "all") return true;
    return prov.category === providerFilter;
  });

  // The model catalog's search + category filter, in one place: the grid and
  // its "nothing matches" empty state must agree on what "matches" means.
  const matchesModel = (m: AIModel): boolean => {
    const q = modelSearch.toLowerCase();
    const matchesSearch =
      !q ||
      m.id.toLowerCase().includes(q) ||
      m.name.toLowerCase().includes(q) ||
      m.provider?.toLowerCase().includes(q);
    if (!matchesSearch) return false;
    if (modelFilter === "keyless") {
      return (
        m.is_free === true &&
        (m.free_status === "no_key_free" ||
          m.quota_type === "keyless_free" ||
          m.quota_type === "keyless" ||
          m.id.startsWith("free:") ||
          m.id === "alpha-free")
      );
    }
    if (modelFilter === "quota") {
      return (
        m.is_free === true &&
        !(
          m.free_status === "no_key_free" ||
          m.quota_type === "keyless_free" ||
          m.quota_type === "keyless" ||
          m.id.startsWith("free:") ||
          m.id === "alpha-free"
        )
      );
    }
    if (modelFilter === "paid") {
      return !m.is_free;
    }
    return true;
  };
  const filteredModels = models.filter(matchesModel);

  return (
    <div className="workspace-section flex-1 min-h-0 overflow-y-auto w-full">
      <div className="mx-auto max-w-6xl space-y-4 px-4 py-5 sm:px-6">
        <PageHeader
          title="Settings"
          description="Control LLM routing, theme appearance, Gateway connectivity, feature flags, and advanced system diagnostics."
          leading={
            <span className="flex size-9 items-center justify-center rounded-xl border border-agent-line-subtle bg-agent-surface-panel text-agent-accent-1">
              <Settings className="size-5" />
            </span>
          }
          actions={
            <>
              <Badge tone={gatewayTone}>
                <Server className="size-3" />
                {gatewayLabel}
              </Badge>
              <Btn variant="ghost" onClick={() => void loadData()} disabled={probing}>
                <RefreshCw className={`size-3.5 ${probing ? "animate-spin" : ""}`} />
                Refresh status
              </Btn>
            </>
          }
          tabs={
            <PageTabs
              items={tabItems}
              value={activeTab}
              onChange={selectTab}
              variant="underline"
              aria-label="Settings domains"
            />
          }
        />

        {notice && <Notice message={notice} />}
        {actionError && <ErrorBox message={actionError} />}
        {error && <ErrorBox message={error} onRetry={() => void loadData()} />}

        {/* TAB CONTENT: GENERAL */}
        {activeTab === "general" && (
          <SectionTabPanel label={settingsTabLabel("general")} active={true} className="space-y-4">
            {/* This is where a name now comes from. Until this field existed the
                app greeted everyone as "MK" - a developer's initials baked into
                five component defaults - so there was no honest way to be called
                anything. Alpha's gateway authenticates requests but exposes no
                display name, so the operator states it here and it is stored on
                this installation (SurrealDB, via /api/preferences/operator.identity).
                Clearing the field is the supported way to go back to the
                anonymous identity. */}
            <SettingsCard
              title="Your name"
              description="Your identity on this Phoenix installation."
            >
              <SettingsRow
                label="Display name"
                description="Used to greet you in the chat landing page and to label the account menu. Stored on this Phoenix installation, not only in this browser. Leave it blank to stay anonymous."
              >
                <div className="space-y-1.5 sm:max-w-md">
                  <div className="flex flex-wrap items-center gap-2">
                    <input
                      className={inputCls}
                      value={operatorDraft}
                      maxLength={64}
                      placeholder="Optional"
                      onChange={(e) => setOperatorDraft(e.target.value)}
                      onKeyDown={(e) => {
                        if (e.key === "Enter") void saveOperatorName();
                      }}
                      aria-label="Your display name"
                    />
                    <Btn variant="primary" onClick={() => void saveOperatorName()}>
                      Save name
                    </Btn>
                    {operatorDraft.trim() && (
                      <Btn
                        variant="ghost"
                        onClick={() => void clearOperatorName()}
                        ariaLabel="Clear: remove your name and return to the anonymous identity"
                      >
                        Clear
                      </Btn>
                    )}
                  </div>
                  <p className="text-xs text-muted-foreground">
                    {savedOperatorName
                      ? `Greeted as "${savedOperatorName}".`
                      : "No name set — Phoenix will not show one."}
                    {operatorDraft.trim() !== (savedOperatorName ?? "") &&
                      ` Unsaved draft${operatorDraft.trim() ? ` (“${operatorDraft.trim()}”)` : ""} — save it to change the greeting.`}
                  </p>
                </div>
              </SettingsRow>
            </SettingsCard>

            <SettingsCard
              title="Workspace Profile"
              description="Instance identity and application metadata"
            >
              <SettingsRow label="Version & update">
                <div className="flex items-center gap-2 flex-wrap justify-end">
                  {/* `fetchOpsVersion` answers "unknown" when it could not read
                      the route; "vunknown" reads as a version claim, so the
                      placeholder is mapped to the shared not-reported word. */}
                  <Badge tone="blue">
                    {opsVersion === "unknown" ? `version ${NOT_REPORTED}` : `v${opsVersion}`}
                  </Badge>
                  <Badge tone={updateBadgeTone}>{updateState}</Badge>
                  <Btn
                    variant="ghost"
                    onClick={() => void handleUpdateCheck()}
                    disabled={updateBusy}
                    ariaLabel="Check update: check the configured GitHub release/branch"
                  >
                    <RefreshCw className={`size-3.5 ${updateBusy ? "animate-spin" : ""}`} />
                    Check update
                  </Btn>
                  {updateState === "UPDATE_AVAILABLE" && updateCanApply && (
                    <Btn
                      onClick={handleUpdateApply}
                      disabled={updateBusy}
                      ariaLabel="Apply update: queue the verified source update"
                    >
                      <RefreshCw className="size-3.5" />
                      Apply update
                    </Btn>
                  )}
                  {updateState === "UPDATE_AVAILABLE" && !updateCanApply && (
                    <span className="max-w-[22rem] text-xs text-agent-status-attention">
                      {updateReason ||
                        "The update is not applicable until the server safety checks pass."}
                    </span>
                  )}
                </div>
              </SettingsRow>
              <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 py-3">
                <div className="p-3 rounded-xl bg-muted/40 border border-border/40">
                  <span className="text-xs uppercase font-semibold text-muted-foreground tracking-wider block">
                    Platform Name
                  </span>
                  <span className="text-sm font-bold text-foreground mt-0.5 block">
                    {branding.name}
                  </span>
                  <span className="text-xs text-muted-foreground mt-1 block">
                    {branding.description}
                  </span>
                </div>
                <div className="p-3 rounded-xl bg-muted/40 border border-border/40">
                  <span className="text-xs uppercase font-semibold text-muted-foreground tracking-wider block">
                    Runtime Architecture
                  </span>
                  <span className="text-sm font-bold text-foreground mt-0.5 block">
                    Rust agent host + React frontend
                  </span>
                  <span className="text-xs text-muted-foreground mt-1 block">
                    SurrealDB is the durable store; capabilities come from plugins
                  </span>
                </div>
                <div className="p-3 rounded-xl bg-muted/40 border border-border/40">
                  <span className="text-xs uppercase font-semibold text-muted-foreground tracking-wider block">
                    Canonical Repository
                  </span>
                  <span className="text-sm font-bold text-foreground mt-0.5 block break-all">
                    {identity?.repositoryUrl ?? "unknown"}
                  </span>
                  <span className="text-xs text-muted-foreground mt-1 block">
                    {`Branch ${identity?.repositoryBranch ?? "unknown"} (source of truth) · Channel ${identity?.releaseChannel ?? "unknown"}`}
                  </span>
                </div>
                <div className="p-3 rounded-xl bg-muted/40 border border-border/40">
                  <span className="text-xs uppercase font-semibold text-muted-foreground tracking-wider block">
                    Instance & Update
                  </span>
                  <span className="text-sm font-bold text-foreground mt-0.5 block">
                    {identity?.agentId ?? NOT_REPORTED}
                  </span>
                  <span className="text-xs text-muted-foreground mt-1 block">
                    {identity?.alphaVersion
                      ? `v${identity.alphaVersion}`
                      : `version ${NOT_REPORTED}`}
                    {` · commit ${identity?.gitCommit ?? NOT_REPORTED}`}
                    {` · update ${updateState === "unknown" ? NOT_REPORTED : updateState}`}
                  </span>
                </div>
              </div>
            </SettingsCard>

            <SettingsCard
              title="Active Feature Flags"
              description="Capabilities reported live from the backend Gateway"
            >
              <div className="py-3">
                <StateBoundary
                  // A read in flight is "reading", not "unreachable": the
                  // failure sentence and its Retry belong to a settled read.
                  loading={probing && features === null}
                  error={
                    !probing && features === null
                      ? "Feature flags could not be read from the Gateway. This is a failed read, not a build with no features."
                      : null
                  }
                  onRetry={() => void loadData()}
                  skeleton={<SkeletonList rows={2} />}
                >
                  {features ? (
                    <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
                      <div className="flex items-center justify-between p-2.5 rounded-xl bg-muted/30 border border-border/40">
                        <div className="flex items-center gap-2">
                          <Sparkles className="size-4 text-primary" />
                          <div>
                            <span className="text-xs font-semibold block">Custom Agents API</span>
                            <span className="text-xs text-muted-foreground block">
                              Dynamic persona generation
                            </span>
                          </div>
                        </div>
                        <CapabilityBadge state={features.agentsApi} />
                      </div>

                      <div className="flex items-center justify-between p-2.5 rounded-xl bg-muted/30 border border-border/40">
                        <div className="flex items-center gap-2">
                          <Zap className="size-4 text-agent-status-attention" />
                          <div>
                            <span className="text-xs font-semibold block">
                              Browser Live Control
                            </span>
                            <span className="text-xs text-muted-foreground block">
                              Automated web exploration
                            </span>
                          </div>
                        </div>
                        <CapabilityBadge state={features.browserControl} />
                      </div>

                      <div className="flex items-center justify-between p-2.5 rounded-xl bg-muted/30 border border-border/40">
                        <div className="flex items-center gap-2">
                          <Terminal className="size-4 text-agent-status-online" />
                          <div>
                            <span className="text-xs font-semibold block">Durable MCP Tasks</span>
                            <span className="text-xs text-muted-foreground block">
                              Model Context Protocol jobs
                            </span>
                          </div>
                        </div>
                        <CapabilityBadge state={features.mcpTasks} />
                      </div>

                      <div className="flex items-center justify-between p-2.5 rounded-xl bg-muted/30 border border-border/40">
                        <div className="flex items-center gap-2">
                          <Layers className="size-4 text-agent-accent-2" />
                          <div>
                            <span className="text-xs font-semibold block">Subagent Batches</span>
                            <span className="text-xs text-muted-foreground block">
                              Parallel background execution
                            </span>
                          </div>
                        </div>
                        <CapabilityBadge state={features.subagentBatches} />
                      </div>
                    </div>
                  ) : null}
                </StateBoundary>
              </div>
            </SettingsCard>
          </SectionTabPanel>
        )}

        {/* TAB CONTENT: APPEARANCE & UX */}
        {activeTab === "appearance" && (
          <SectionTabPanel
            label={settingsTabLabel("appearance")}
            active={true}
            className="space-y-4"
          >
            <SettingsCard
              title="Theme & Visual Styling"
              description="Customize the color scheme and appearance"
            >
              <div className="py-3">
                {/* These three were `<div onClick>`: not focusable, not in the tab
                    order, and not activatable with Enter or Space, so the theme
                    could only be changed with a mouse. `SelectableCard` renders a
                    real button inside a `radiogroup` so the choice is announced and
                    keyboard-reachable. The visual classes are unchanged. */}
                <SelectableGroup
                  label="Colour theme"
                  className="grid grid-cols-1 sm:grid-cols-3 gap-3"
                >
                  <SelectableCard
                    selected={themeMode === "dark"}
                    onSelect={() => void handleThemeChange("dark")}
                    ariaLabel="Dark theme"
                  >
                    <div className="flex items-center justify-between">
                      <span className="text-xs font-bold text-foreground">Dark Theme</span>
                      {themeMode === "dark" && <CheckCircle2 className="size-4 text-primary" />}
                    </div>
                    <p className="text-xs text-muted-foreground mt-1">
                      High-contrast dark mode tailored for developer productivity
                    </p>
                  </SelectableCard>

                  <SelectableCard
                    selected={themeMode === "light"}
                    onSelect={() => void handleThemeChange("light")}
                    ariaLabel="Light theme"
                  >
                    <div className="flex items-center justify-between">
                      <span className="text-xs font-bold text-foreground">Light Theme</span>
                      {themeMode === "light" && <CheckCircle2 className="size-4 text-primary" />}
                    </div>
                    <p className="text-xs text-muted-foreground mt-1">
                      Crisp light mode with clear typography and soft borders
                    </p>
                  </SelectableCard>

                  <SelectableCard
                    selected={themeMode === "system"}
                    onSelect={() => void handleThemeChange("system")}
                    ariaLabel="Match system theme"
                  >
                    <div className="flex items-center justify-between">
                      <span className="text-xs font-bold text-foreground">System (Default)</span>
                      {themeMode === "system" && <CheckCircle2 className="size-4 text-primary" />}
                    </div>
                    <p className="text-xs text-muted-foreground mt-1">
                      Follows your OS light/dark preference - what applies when nothing is chosen
                    </p>
                  </SelectableCard>
                </SelectableGroup>
              </div>
            </SettingsCard>

            <SettingsCard title="Interface Density & UX Flow">
              <SettingsRow
                label="Compact Density"
                description="Tighter line heights and padding across views"
              >
                <input
                  type="checkbox"
                  checked={compactDensity}
                  onChange={(e) => void handleDensityChange(e.target.checked)}
                  aria-label="Compact Density"
                  className="size-4 text-primary rounded border-border focus:ring-primary/40 cursor-pointer"
                />
              </SettingsRow>

              <SettingsRow label="AI Follow-up Suggestions">
                <div className="flex flex-col items-end gap-1.5 sm:max-w-md">
                  {/* This checkbox wrote `alpha_suggestions_auto` to localStorage,
                      but the runtime reads `assist.suggestionsEnabled()`, which
                      asks the Gateway. Nothing ever read the local key, so the
                      control reported a change that had no effect whatsoever - a
                      settings toggle that silently did nothing. It is now a
                      read-only reflection of the server value, with the reason it
                      is off, and the local override is gone rather than left
                      behind as a key nothing consumes. */}
                  <Badge
                    tone={
                      suggestionsState === true
                        ? "green"
                        : suggestionsState === false
                          ? "gray"
                          : "amber"
                    }
                  >
                    {suggestionsState === true
                      ? "Enabled by server"
                      : suggestionsState === false
                        ? "Off by server"
                        : NOT_REPORTED}
                  </Badge>
                  <p className="text-right text-xs text-muted-foreground">
                    Server-controlled by <code className="font-mono">suggestions.enabled</code> in{" "}
                    <code className="font-mono">config.yaml</code>. Phoenix reads the Gateway's real
                    value and does not override it.
                  </p>
                </div>
              </SettingsRow>
            </SettingsCard>
          </SectionTabPanel>
        )}

        {/* TAB CONTENT: MODELS */}
        {activeTab === "models" && (
          <SectionTabPanel label={settingsTabLabel("models")} active={true} className="space-y-4">
            <SettingsCard
              title="Model & API Key Configuration Studio"
              description="Select your primary LLM reasoning engine, manage API keys for free/commercial providers, or probe today's live keyless models."
            >
              <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-3 py-3">
                <div className="flex items-center gap-2">
                  {/* The bot profile breadcrumb pattern (documented at
                      `PageCrumb` in components/ui.tsx): the parent is a named
                      control and the current page is a location, not a second
                      button. The icon-only arrow it replaces named nothing
                      without a tooltip. */}
                  {onOpenView && (
                    <PageCrumb
                      parent="Chat"
                      current="Settings"
                      onOpenParent={() => onOpenView("chat")}
                    />
                  )}
                  <span className="text-xs font-semibold uppercase tracking-wide text-muted-foreground">
                    Active model
                  </span>
                </div>
                <div className="flex items-center gap-2 flex-wrap">
                  <Btn
                    variant="ghost"
                    onClick={() => {
                      void (async () => {
                        setProbingFree(true);
                        setProbeSummary(null);
                        try {
                          const result = await probeFreeModels();
                          // `probes` is `Record<string, any>` on the wire; treat each
                          // value as unknown and only count one that measurably says ok.
                          const probedEndpoints: unknown[] = Object.values(result.probes ?? {});
                          const online = probedEndpoints.filter(
                            (p) =>
                              typeof p === "object" && p !== null && "ok" in p && p.ok === true,
                          ).length;
                          const totalCount = probedEndpoints.length;
                          setProbeSummary(
                            `⚡ Probed ${totalCount} endpoints: ${online} online & ready today.`,
                          );
                          flash(
                            `Free catalog probed: ${result.synced_models_count} models synced.`,
                          );
                          await loadData();
                          if (onModelsUpdated) await onModelsUpdated();
                        } catch (e) {
                          setActionError(actionFailureText(e, "Free probe failed"));
                        } finally {
                          setProbingFree(false);
                        }
                      })();
                    }}
                    disabled={probingFree}
                    className="text-agent-status-attention border-agent-status-attention/30 hover:bg-agent-status-attention/10"
                  >
                    <Zap
                      className={`size-3.5 ${probingFree ? "animate-spin text-agent-status-attention" : ""}`}
                    />
                    {probingFree ? "Probing Free Models…" : "⚡ Probe Today's Free Models"}
                  </Btn>
                  <Btn variant="ghost" onClick={() => void loadData()}>
                    <RefreshCw className="size-3.5" /> Refresh
                  </Btn>
                  {onOpenView && (
                    <Btn variant="primary" onClick={() => onOpenView("chat")}>
                      ← Return to Chat
                    </Btn>
                  )}
                </div>
              </div>

              {probeSummary && (
                <div className="my-3 p-2.5 rounded-xl bg-agent-status-attention/10 border border-agent-status-attention/30 text-xs font-medium text-agent-status-attention flex items-center justify-between">
                  <span>{probeSummary}</span>
                  <button
                    type="button"
                    onClick={() => setProbeSummary(null)}
                    className="text-muted-foreground hover:text-foreground text-xs"
                  >
                    Dismiss
                  </button>
                </div>
              )}

              {/* Currently Active Model Highlight */}
              <div className="my-3 p-3 rounded-xl bg-primary/5 border border-primary/20 flex flex-col sm:flex-row sm:items-center justify-between gap-2">
                <div className="flex items-center gap-2.5">
                  <div className="size-8 rounded-lg bg-primary/10 flex items-center justify-center font-bold text-primary shrink-0">
                    <Cpu className="size-4" />
                  </div>
                  <div>
                    <div className="flex items-center gap-2">
                      <span className="text-xs font-bold text-foreground">
                        Active Model:{" "}
                        {models.find((m) => m.id === selectedModel)?.name || selectedModel}
                      </span>
                      <Badge tone="blue">Selected</Badge>
                    </div>
                    <span className="text-xs font-mono text-muted-foreground block truncate">
                      {selectedModel}
                    </span>
                  </div>
                </div>
                <span className="text-xs text-muted-foreground">
                  All agent tasks, tools, and slash commands execute with this engine.
                </span>
              </div>
            </SettingsCard>

            <SettingsCard
              title={
                modelsLoading || modelsUnavailable
                  ? "Available Reasoning Models"
                  : `Available Reasoning Models (${models.length})`
              }
              description="Click any model card to set it as the active reasoning engine."
            >
              <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-2 py-3">
                {/* Search */}
                <div className="relative">
                  <Search className="size-3.5 absolute left-2.5 top-1/2 -translate-y-1/2 text-muted-foreground" />
                  <input
                    type="text"
                    value={modelSearch}
                    onChange={(e) => setModelSearch(e.target.value)}
                    placeholder="Filter models…"
                    className="text-xs bg-muted/50 border border-border rounded-lg pl-8 pr-2.5 py-1 text-foreground focus:outline-none focus:ring-1 focus:ring-primary w-40"
                  />
                </div>
                {/* Model Category Filters */}
                <div className="flex items-center gap-1">
                  {MODEL_FILTERS.map((f) => (
                    <button
                      key={f.id}
                      type="button"
                      onClick={() => setModelFilter(f.id)}
                      className={`px-2 py-1 text-xs rounded-lg transition-colors ${
                        modelFilter === f.id
                          ? "bg-primary text-primary-foreground font-semibold"
                          : "bg-muted/40 text-muted-foreground hover:bg-muted hover:text-foreground"
                      }`}
                    >
                      {f.label}
                    </button>
                  ))}
                </div>
              </div>

              <div className="pb-3">
                {modelsUnavailable && (
                  <div className="pb-3">
                    <ErrorBox
                      message="The model catalog could not be read from the Gateway, so the models it offers are unknown rather than none. Any cards still shown are from an earlier read and may be stale."
                      onRetry={() => void loadData()}
                    />
                  </div>
                )}
                <StateBoundary
                  loading={modelsLoading}
                  skeleton={<SkeletonList rows={3} />}
                  empty={!modelsLoading && !modelsUnavailable && models.length === 0}
                  emptyState={
                    <EmptyState
                      title="No models listed"
                      hint="The Gateway returned an empty model catalog, so the default router is used until one is added."
                    />
                  }
                >
                  <SelectableGroup
                    label="Model catalog — choose the active model"
                    className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-3"
                  >
                    {filteredModels.map((m) => {
                      const isSelected = selectedModel === m.id;
                      const isKeyless = Boolean(
                        m.is_free &&
                          (m.free_status === "no_key_free" ||
                            m.quota_type === "keyless_free" ||
                            m.id.startsWith("free:") ||
                            m.id === "alpha-free"),
                      );

                      return (
                        <SelectableCard
                          key={m.id}
                          selected={isSelected}
                          ariaLabel={`Select model ${m.name}`}
                          onSelect={() => void selectModel(m.id, m.name)}
                          // This card was a `<div onClick>`, which is not a
                          // control: not focusable, absent from the tab order,
                          // and not activatable with Enter or Space. Choosing the
                          // active LLM - the most consequential control in the
                          // product - was mouse-only. The selected/unselected
                          // classes are carried over verbatim via baseClassName.
                          baseClassName={
                            isSelected
                              ? "border-primary bg-primary/5 ring-1 ring-primary elev-1"
                              : "border-border/60 bg-muted/20 hover:bg-muted/50 hover:border-primary/40"
                          }
                          className="flex flex-col justify-between"
                        >
                          <div>
                            <div className="flex items-start justify-between gap-1.5">
                              <span className="text-xs font-bold text-foreground leading-snug">
                                {m.name}
                              </span>
                              <Badge
                                tone={
                                  isSelected
                                    ? "blue"
                                    : isKeyless
                                      ? "purple"
                                      : m.is_free
                                        ? "green"
                                        : "gray"
                                }
                              >
                                {isKeyless
                                  ? "✨ Free No Key"
                                  : m.is_free
                                    ? "🎁 Free Quota"
                                    : m.provider || "Standard"}
                              </Badge>
                            </div>
                            <p className="text-xs text-muted-foreground mt-1 font-mono truncate">
                              {m.id}
                            </p>
                            {m.description && (
                              <p className="text-xs text-muted-foreground mt-2 line-clamp-2">
                                {m.description}
                              </p>
                            )}
                          </div>

                          <div className="mt-3 pt-2 border-t border-border/40 flex flex-col gap-1.5 text-xs">
                            {/* Capability chips: image input, tools, thinking,
                                  effort, generation modalities, context window and
                                  price. Each is tri-state — supported, explicitly
                                  unsupported, or not reported — because an
                                  unreported capability is not a missing one. */}
                            <ModelCapabilityBadges capabilities={capabilitiesOf(m)} />
                            {/* The declared effort ladder, spelled out. A model with none says so rather than
                                  implying a control exists — that is the same honesty rule the composer picker
                                  follows, and a badge that claims an "effort" nobody can choose is worse than
                                  no badge. */}
                            <div className="flex items-center gap-1 text-muted-foreground">
                              {effortLadderOf(m).length > 0 ? (
                                <span
                                  className="text-agent-status-attention/80"
                                  title={`Reasoning effort levels: ${effortLadderOf(m).join(", ")}${
                                    m.default_reasoning_effort
                                      ? ` (defaults to ${m.default_reasoning_effort})`
                                      : ""
                                  }`}
                                >
                                  • effort:{" "}
                                  {effortLadderOf(m)
                                    .map((rung) => EFFORT_LABELS[rung] ?? rung)
                                    .join(" / ")}
                                </span>
                              ) : (
                                capabilitiesOf(m).thinking === true && (
                                  <span className="opacity-70">• effort fixed by provider</span>
                                )
                              )}
                              <span>• {m.provider}</span>
                            </div>
                            <div className="flex items-center gap-1 font-semibold">
                              {isSelected ? (
                                <span className="text-primary flex items-center gap-1">
                                  <CheckCircle2 className="size-3.5" /> Active
                                </span>
                              ) : (
                                <span className="text-muted-foreground group-hover:text-foreground">
                                  Select
                                </span>
                              )}
                            </div>
                          </div>
                        </SelectableCard>
                      );
                    })}
                  </SelectableGroup>
                  {models.length > 0 && filteredModels.length === 0 && (
                    <div className="pt-3">
                      <EmptyState
                        title="No models match this filter"
                        hint={`Nothing in the ${models.length}-model catalog matches “${modelSearch.trim() || modelFilter}”.`}
                        action={
                          <Btn
                            variant="ghost"
                            onClick={() => {
                              setModelSearch("");
                              setModelFilter("all");
                            }}
                          >
                            Clear filters
                          </Btn>
                        }
                      />
                    </div>
                  )}
                </StateBoundary>
              </div>
            </SettingsCard>

            {/* Context windows: how much prompt each model actually accepts */}
            <SettingsCard
              title="Context windows"
              description="How much prompt each model actually accepts. The usable figure is the declared window minus the response and next-turn reserves, because both are paid for out of the same window."
            >
              <div className="py-3">
                <ContextWindowsPanel />
              </div>
            </SettingsCard>
          </SectionTabPanel>
        )}

        {/* TAB CONTENT: PROVIDERS & KEYS */}
        {activeTab === "providers" && (
          <SectionTabPanel
            label={settingsTabLabel("providers")}
            active={true}
            className="space-y-4"
          >
            {/* Section 1: Provider API Key Management Studio */}
            <SettingsCard
              title="Provider Credentials & Free Quota Hub"
              description="Enter your API keys to unlock models. Keys are securely injected into the runtime environment without requiring a server reboot."
            >
              {/* Category Filter Pills */}
              <div className="flex items-center gap-1 overflow-x-auto py-3 max-w-full">
                {PROVIDER_FILTERS.map((cat) => (
                  <button
                    key={cat.id}
                    type="button"
                    onClick={() => setProviderFilter(cat.id)}
                    className={`px-2.5 py-1 text-xs font-medium rounded-lg transition-colors whitespace-nowrap ${
                      providerFilter === cat.id
                        ? "bg-primary text-primary-foreground font-semibold"
                        : "bg-muted/50 text-muted-foreground hover:bg-muted hover:text-foreground"
                    }`}
                  >
                    {cat.label}
                  </button>
                ))}
              </div>

              <div className="pb-3">
                <StateBoundary
                  error={
                    providersCatalogUnavailable
                      ? "Could not read the provider catalog from the Gateway. This is a failed request, not an empty catalog. Check that the Gateway is running and that config.yaml declares providers under `model_catalog:`."
                      : null
                  }
                  onRetry={() => void loadData()}
                  empty={!providersCatalogUnavailable && providersCatalog.length === 0}
                  emptyState={
                    <EmptyState
                      title="No providers declared"
                      hint="Add entries under `model_catalog:` in config.yaml (see config.example.yaml) to offer providers here."
                    />
                  }
                >
                  <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
                    {filteredProviders.map((prov) => {
                      const isKeyless = prov.category === "keyless_free";
                      const isConfigured = prov.configured;
                      const keyVal = keyInputs[prov.id] ?? "";
                      const isSecretShown = Boolean(showSecrets[prov.id]);
                      const isSavingThis = savingProvider === prov.id;

                      return (
                        <div
                          key={prov.id}
                          className={`p-3.5 rounded-xl border transition-all space-y-2.5 ${
                            isConfigured
                              ? "border-agent-status-online/30 bg-agent-status-online/[0.02]"
                              : "border-border/60 bg-muted/20"
                          }`}
                        >
                          <div className="flex items-start justify-between gap-2">
                            <div>
                              <div className="flex items-center gap-2">
                                <span className="text-xs font-bold text-foreground">
                                  {prov.name}
                                </span>
                                <Badge
                                  tone={
                                    isKeyless
                                      ? "purple"
                                      : prov.category === "recurring_free"
                                        ? "green"
                                        : prov.category === "free_gateway"
                                          ? "blue"
                                          : prov.category === "trial_credits"
                                            ? "amber"
                                            : "gray"
                                  }
                                >
                                  {isKeyless
                                    ? "✨ Keyless Free"
                                    : prov.category === "recurring_free"
                                      ? "🎁 $0 Free Quota"
                                      : prov.category === "free_gateway"
                                        ? "🌐 Gateway"
                                        : prov.category === "trial_credits"
                                          ? "🎟️ Free Credits"
                                          : "🚀 Commercial"}
                                </Badge>
                              </div>
                              <p className="text-xs text-muted-foreground mt-0.5">
                                {prov.free_tier_note}
                              </p>
                            </div>
                            <Badge tone={isConfigured ? "green" : "gray"}>
                              {isKeyless
                                ? "Active"
                                : isConfigured
                                  ? `Key Set (${prov.masked_key || "****"})`
                                  : "No Key"}
                            </Badge>
                          </div>

                          {/* Default Models Tags */}
                          {prov.default_models && prov.default_models.length > 0 && (
                            <div className="space-y-1">
                              <span className="text-xs uppercase font-semibold text-muted-foreground tracking-wider block">
                                Included Models (Click to switch)
                              </span>
                              <div className="flex items-center gap-1.5 flex-wrap">
                                {prov.default_models.map((dm) => {
                                  const isThisModelSelected = selectedModel === dm.id;
                                  return (
                                    <button
                                      key={dm.id}
                                      type="button"
                                      onClick={() => void selectModel(dm.id, dm.name)}
                                      className={`text-xs px-2 py-0.5 rounded-md font-mono transition-colors border ${
                                        isThisModelSelected
                                          ? "bg-primary text-primary-foreground border-primary font-bold shadow-xs"
                                          : "bg-muted/60 text-muted-foreground hover:text-foreground hover:bg-muted border-border/40"
                                      }`}
                                    >
                                      {dm.id.replace(/^free:[^:]+:/, "").slice(0, 24)}
                                      {isThisModelSelected && " ✓"}
                                    </button>
                                  );
                                })}
                              </div>
                            </div>
                          )}

                          {/* API Key Form for non-keyless providers */}
                          {!isKeyless && (
                            <div className="pt-1 border-t border-border/40 space-y-2">
                              <div className="flex items-center gap-2">
                                <div className="relative flex-1">
                                  <input
                                    type={isSecretShown ? "text" : "password"}
                                    value={keyVal}
                                    onChange={(e) =>
                                      setKeyInputs((prev) => ({
                                        ...prev,
                                        [prov.id]: e.target.value,
                                      }))
                                    }
                                    placeholder={
                                      isConfigured
                                        ? "Enter new key to replace..."
                                        : `Paste ${prov.key_env || "API key"}...`
                                    }
                                    className="w-full text-xs bg-muted/50 border border-border/70 rounded-lg pl-2.5 pr-8 py-1.5 font-mono text-foreground focus:outline-none focus:ring-1 focus:ring-primary"
                                  />
                                  <button
                                    type="button"
                                    onClick={() =>
                                      setShowSecrets((prev) => ({
                                        ...prev,
                                        [prov.id]: !isSecretShown,
                                      }))
                                    }
                                    className="absolute right-2 top-1/2 -translate-y-1/2 text-muted-foreground hover:text-foreground"
                                    aria-label="Toggle secret visibility"
                                  >
                                    {isSecretShown ? (
                                      <EyeOff className="size-3.5" />
                                    ) : (
                                      <Eye className="size-3.5" />
                                    )}
                                  </button>
                                </div>
                                <button
                                  type="button"
                                  disabled={!keyVal.trim() || isSavingThis}
                                  onClick={() => {
                                    void (async () => {
                                      setSavingProvider(prov.id);
                                      try {
                                        await configureProviderCredentials({
                                          provider: prov.id,
                                          api_key: keyVal.trim(),
                                        });
                                        flash(`✅ Configured ${prov.name} API key!`);
                                        setKeyInputs((prev) => ({ ...prev, [prov.id]: "" }));
                                        await loadData();
                                        if (onModelsUpdated) await onModelsUpdated();
                                      } catch (err) {
                                        setActionError(
                                          actionFailureText(err, "Failed to configure provider"),
                                        );
                                      } finally {
                                        setSavingProvider(null);
                                      }
                                    })();
                                  }}
                                  className="px-3 py-1.5 rounded-lg bg-primary text-primary-foreground text-xs font-semibold hover:opacity-95 disabled:opacity-40 shrink-0"
                                >
                                  {isSavingThis ? "Saving…" : "Save Key"}
                                </button>
                                {isConfigured && (
                                  <button
                                    type="button"
                                    disabled={isSavingThis}
                                    onClick={() => {
                                      void (async () => {
                                        setSavingProvider(prov.id);
                                        try {
                                          await configureProviderCredentials({
                                            provider: prov.id,
                                            remove: true,
                                          });
                                          flash(`Removed key for ${prov.name}`);
                                          await loadData();
                                          if (onModelsUpdated) await onModelsUpdated();
                                        } catch (err) {
                                          setActionError(
                                            actionFailureText(err, "Failed to remove key"),
                                          );
                                        } finally {
                                          setSavingProvider(null);
                                        }
                                      })();
                                    }}
                                    className="p-1.5 rounded-lg border border-destructive/30 text-destructive hover:bg-destructive/10 shrink-0"
                                    aria-label="Remove key"
                                  >
                                    <Trash2 className="size-3.5" />
                                  </button>
                                )}
                              </div>
                              {prov.portal_url && (
                                <div className="flex items-center justify-between text-xs text-muted-foreground">
                                  <span>
                                    Env: <code>${prov.key_env}</code>
                                  </span>
                                  <a
                                    href={prov.portal_url}
                                    target="_blank"
                                    rel="noopener noreferrer"
                                    className="inline-flex items-center gap-1 text-primary hover:underline font-semibold"
                                  >
                                    Get Free API Key <ExternalLink className="size-2.5" />
                                  </a>
                                </div>
                              )}
                            </div>
                          )}
                        </div>
                      );
                    })}
                  </div>
                  {providersCatalog.length > 0 && filteredProviders.length === 0 && (
                    <div className="pt-3">
                      <EmptyState
                        title="No providers match this filter"
                        hint="The catalog was read, and none of its providers is in this category."
                        action={
                          <Btn variant="ghost" onClick={() => setProviderFilter("all")}>
                            Show all providers
                          </Btn>
                        }
                      />
                    </div>
                  )}
                </StateBoundary>
              </div>
            </SettingsCard>

            {/* Section 2: Add Custom / Local OpenAI-Compatible Model */}
            <SettingsCard
              title="Connect Custom or Local Endpoint (Ollama, LM Studio, vLLM, Private Proxy)"
              description="Connect local AI servers running on your machine or any OpenAI-compatible custom gateway."
            >
              <div className="flex items-center gap-2 flex-wrap text-xs py-3">
                <span className="text-xs font-semibold text-muted-foreground">Quick Presets:</span>
                <button
                  type="button"
                  onClick={() => {
                    setCustomBaseUrl(ollamaBaseUrl());
                    setCustomModelId("llama3.2");
                    setCustomDisplayName("Ollama LLaMA 3.2");
                    setCustomApiKey("ollama");
                  }}
                  className="px-2 py-0.5 rounded-md border border-border bg-muted/40 hover:bg-muted text-xs"
                >
                  🦙 Ollama ({endpoints.ollama})
                </button>
                <button
                  type="button"
                  onClick={() => {
                    setCustomBaseUrl(lmStudioBaseUrl());
                    setCustomModelId("local-model");
                    setCustomDisplayName("LM Studio Local");
                    setCustomApiKey("lm-studio");
                  }}
                  className="px-2 py-0.5 rounded-md border border-border bg-muted/40 hover:bg-muted text-xs"
                >
                  🧪 LM Studio ({endpoints.lm_studio})
                </button>
                <button
                  type="button"
                  onClick={() => {
                    setCustomBaseUrl(vllmBaseUrl());
                    setCustomModelId("deepseek-r1");
                    setCustomDisplayName("vLLM DeepSeek R1");
                  }}
                  className="px-2 py-0.5 rounded-md border border-border bg-muted/40 hover:bg-muted text-xs"
                >
                  ⚡ vLLM Server ({endpoints.vllm})
                </button>
              </div>

              <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-2.5 py-3">
                <div>
                  <label
                    htmlFor={customModelIdField}
                    className="text-xs font-semibold uppercase text-muted-foreground block mb-1"
                  >
                    Model ID (Identifier) *
                  </label>
                  <input
                    id={customModelIdField}
                    type="text"
                    value={customModelId}
                    onChange={(e) => setCustomModelId(e.target.value)}
                    placeholder="e.g. llama3.2 or custom-gpt"
                    className="w-full text-xs bg-muted/50 border border-border/70 rounded-lg px-2.5 py-1.5 text-foreground font-mono focus:outline-none focus:ring-1 focus:ring-primary"
                  />
                </div>
                <div>
                  <label
                    htmlFor={customDisplayNameField}
                    className="text-xs font-semibold uppercase text-muted-foreground block mb-1"
                  >
                    Display Name
                  </label>
                  <input
                    id={customDisplayNameField}
                    type="text"
                    value={customDisplayName}
                    onChange={(e) => setCustomDisplayName(e.target.value)}
                    placeholder="e.g. Local LLaMA 3.2"
                    className="w-full text-xs bg-muted/50 border border-border/70 rounded-lg px-2.5 py-1.5 text-foreground focus:outline-none focus:ring-1 focus:ring-primary"
                  />
                </div>
                <div>
                  <label
                    htmlFor={customBaseUrlField}
                    className="text-xs font-semibold uppercase text-muted-foreground block mb-1"
                  >
                    Base URL
                  </label>
                  <input
                    id={customBaseUrlField}
                    type="text"
                    value={customBaseUrl}
                    onChange={(e) => setCustomBaseUrl(e.target.value)}
                    placeholder={ollamaBaseUrl()}
                    className="w-full text-xs bg-muted/50 border border-border/70 rounded-lg px-2.5 py-1.5 text-foreground font-mono focus:outline-none focus:ring-1 focus:ring-primary"
                  />
                  <p className="mt-1 text-xs text-muted-foreground">
                    Optional: blank uses the Ollama URL ({ollamaBaseUrl()}).
                  </p>
                </div>
                <div>
                  <label
                    htmlFor={customApiKeyField}
                    className="text-xs font-semibold uppercase text-muted-foreground block mb-1"
                  >
                    API Key (Optional for local)
                  </label>
                  <input
                    id={customApiKeyField}
                    type="password"
                    value={customApiKey}
                    onChange={(e) => setCustomApiKey(e.target.value)}
                    placeholder="sk-... or ollama"
                    className="w-full text-xs bg-muted/50 border border-border/70 rounded-lg px-2.5 py-1.5 text-foreground font-mono focus:outline-none focus:ring-1 focus:ring-primary"
                  />
                </div>
              </div>

              <div className="flex justify-end py-3">
                <button
                  type="button"
                  disabled={!customModelId.trim() || savingCustom}
                  onClick={() => {
                    void (async () => {
                      setSavingCustom(true);
                      try {
                        await configureProviderCredentials({
                          provider: "custom",
                          model_id: customModelId.trim(),
                          display_name: customDisplayName.trim() || customModelId.trim(),
                          base_url: customBaseUrl.trim() || ollamaBaseUrl(),
                          api_key: customApiKey.trim() || "ollama",
                        });
                        const targetId = customModelId.trim();
                        const previousModel = selectedModel;
                        setSelectedModel(targetId);
                        onModelChange?.(targetId);
                        await writeServerPreference(
                          "composer.model",
                          { selected_model: targetId },
                          () => {
                            setSelectedModel(previousModel);
                            onModelChange?.(previousModel);
                          },
                        );
                        flash(`✅ Added custom model ${targetId}!`);
                        setCustomModelId("");
                        setCustomDisplayName("");
                        await loadData();
                        if (onModelsUpdated) await onModelsUpdated();
                      } catch (err) {
                        setActionError(actionFailureText(err, "Failed to add custom model"));
                      } finally {
                        setSavingCustom(false);
                      }
                    })();
                  }}
                  className="px-4 py-1.5 rounded-lg bg-primary text-primary-foreground text-xs font-semibold hover:opacity-95 disabled:opacity-40"
                >
                  {savingCustom ? "Registering…" : "Add & Select Model"}
                </button>
              </div>
            </SettingsCard>
          </SectionTabPanel>
        )}

        {/* TAB CONTENT: CONNECTIVITY & APIS */}
        {activeTab === "connectivity" && (
          <SectionTabPanel
            label={settingsTabLabel("connectivity")}
            active={true}
            className="space-y-4"
          >
            <SettingsCard
              title="Gateway & Router Connectivity"
              description="Real-time status of backend service endpoints"
            >
              <div className="flex flex-wrap items-center justify-between gap-2 py-3">
                <span className="text-xs font-semibold uppercase tracking-wide text-muted-foreground">
                  Subsystem probes
                </span>
                <Badge
                  tone={probing ? "gray" : probesUnavailable ? "gray" : isOnline ? "green" : "red"}
                >
                  {probing
                    ? "Checking subsystems…"
                    : probesUnavailable
                      ? "Subsystem status unavailable"
                      : `${onlineCount}/${probes.length} subsystems online`}
                </Badge>
              </div>

              <div className="pb-3">
                <StateBoundary
                  loading={probing && probes.length === 0}
                  skeleton={<SkeletonList rows={3} />}
                  error={probesUnavailable ? "Subsystem status unavailable." : null}
                  onRetry={() => void loadData()}
                  empty={!probing && !probesUnavailable && probes.length === 0}
                  emptyState={
                    <EmptyState
                      title="No subsystem probes"
                      hint="The Gateway answered but reported none, so every subsystem count is a measured zero, not a failed check."
                    />
                  }
                >
                  <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-2.5">
                    {probes.map((p) => (
                      <div
                        key={p.key}
                        className="p-3 rounded-xl bg-muted/30 border border-border/50 space-y-1.5"
                      >
                        <div className="flex items-center justify-between">
                          <span className="text-xs font-bold text-foreground">{p.label}</span>
                          <Badge tone={p.ok ? "green" : p.ok === null ? "gray" : "red"}>
                            {p.ok ? "Healthy" : p.ok === null ? "Not reported" : "Offline"}
                          </Badge>
                        </div>
                        <p className="text-xs text-muted-foreground line-clamp-2">{p.blurb}</p>
                        <div className="flex items-center justify-between text-xs text-muted-foreground font-mono pt-1 border-t border-border/40">
                          <span className="truncate max-w-[140px]">{p.detail}</span>
                          <span>{p.ms ? `${p.ms}ms` : "—"}</span>
                        </div>
                      </div>
                    ))}
                  </div>
                </StateBoundary>
              </div>
            </SettingsCard>

            <SettingsCard
              title="API Routing Overview"
              description="Gateway routes exposed through the reverse-proxy:"
            >
              <div className="grid grid-cols-1 sm:grid-cols-2 md:grid-cols-3 gap-2 text-xs font-mono py-3">
                <div className="p-2 rounded-lg bg-muted/40 border border-border/40">
                  <span className="text-primary font-semibold">/api/threads</span>
                  <span className="block text-xs text-muted-foreground mt-0.5">
                    Runs, messages & history
                  </span>
                </div>
                <div className="p-2 rounded-lg bg-muted/40 border border-border/40">
                  <span className="text-primary font-semibold">/api/models</span>
                  <span className="block text-xs text-muted-foreground mt-0.5">
                    Model catalog & quota
                  </span>
                </div>
                <div className="p-2 rounded-lg bg-muted/40 border border-border/40">
                  <span className="text-primary font-semibold">/api/commands</span>
                  <span className="block text-xs text-muted-foreground mt-0.5">
                    Master slash engine
                  </span>
                </div>
                <div className="p-2 rounded-lg bg-muted/40 border border-border/40">
                  <span className="text-primary font-semibold">/api/mcp</span>
                  <span className="block text-xs text-muted-foreground mt-0.5">
                    External MCP tools & servers
                  </span>
                </div>
                <div className="p-2 rounded-lg bg-muted/40 border border-border/40">
                  <span className="text-primary font-semibold">/api/system</span>
                  <span className="block text-xs text-muted-foreground mt-0.5">
                    Live host RAM, CPU, GPU
                  </span>
                </div>
                <div className="p-2 rounded-lg bg-muted/40 border border-border/40">
                  <span className="text-primary font-semibold">/api/ops</span>
                  <span className="block text-xs text-muted-foreground mt-0.5">
                    Ops health & manifest
                  </span>
                </div>
              </div>
            </SettingsCard>
          </SectionTabPanel>
        )}

        {/* TAB CONTENT: DIAGNOSTICS & SYSTEM */}
        {activeTab === "diagnostics" && (
          <SectionTabPanel
            label={settingsTabLabel("diagnostics")}
            active={true}
            className="space-y-4"
          >
            <SettingsCard
              title="Integration Coverage Manifest"
              description="System-wide wiring proofs and capability statistics"
            >
              {onOpenView && (
                <div className="flex justify-end py-3">
                  <Btn variant="ghost" onClick={() => onOpenView("integration")}>
                    Open Full Integration View
                  </Btn>
                </div>
              )}

              <div className="pb-3">
                <StateBoundary
                  error={integrationHealth ? null : "Manifest details currently unavailable."}
                  onRetry={() => void loadData()}
                >
                  {integrationHealth ? (
                    Object.keys(integrationHealth.coverage).length === 0 ? (
                      <EmptyState
                        title="No coverage reported"
                        hint="The Gateway returned no coverage classes; with no readable manifest there is nothing to diff."
                      />
                    ) : (
                      <div className="grid grid-cols-2 sm:grid-cols-4 gap-2">
                        {Object.entries(integrationHealth.coverage).map(([k, v]) => (
                          <div
                            key={k}
                            className="p-3 rounded-xl bg-muted/30 border border-border/40"
                          >
                            <span className="text-xs uppercase font-semibold text-muted-foreground block">
                              {k}
                            </span>
                            <div className="mt-1 flex items-baseline gap-1">
                              <span className="text-base font-bold text-foreground">{v.wired}</span>
                              <span className="text-xs text-muted-foreground">/ {v.total}</span>
                            </div>
                            <span className="text-xs text-agent-status-online block mt-0.5">
                              {v.total > 0
                                ? `${Math.round((v.wired / v.total) * 100)}% wired`
                                : "No entries"}
                            </span>
                          </div>
                        ))}
                      </div>
                    )
                  ) : null}
                </StateBoundary>
              </div>
            </SettingsCard>

            <SettingsCard
              title="Troubleshooting & Cache Reset"
              description="Quick actions to recover from stale local state or broken sessions"
            >
              <div className="flex items-center gap-2 flex-wrap py-3">
                <Btn
                  variant="ghost"
                  title="A normal page reload - it re-fetches the app, but does not bypass the browser cache"
                  onClick={() => {
                    if (typeof window !== "undefined") {
                      window.location.reload();
                    }
                  }}
                >
                  <RefreshCw className="size-3.5" /> Reload Web App
                </Btn>
                <Btn
                  variant="ghost"
                  onClick={() => {
                    void clearLocalStore()
                      .then(() => flash("Cleared local temporary thread cache."))
                      .catch(() =>
                        setActionError(
                          "The local cache could not be cleared; nothing was deleted.",
                        ),
                      );
                  }}
                >
                  Clear Local Session Cache
                </Btn>
              </div>
            </SettingsCard>

            <SettingsCard
              title="Voice & Speakers"
              description="Wake word, speech engines, and speaker playback (observed from the gateway capabilities report)."
            >
              <div className="py-3">
                {voiceReportError ? (
                  <ErrorBox
                    message={`Capabilities unavailable: ${voiceReportError}`}
                    onRetry={reloadVoiceReport}
                  />
                ) : !voiceReport ? (
                  <SkeletonList rows={3} />
                ) : (
                  <div className="space-y-3">
                    {voiceReport.voice.enabled ? (
                      <p className="text-xs text-muted-foreground">
                        {/* Wake word is configuration: an engine that was never
                            chosen says "not set". Threshold and armed-by-default
                            are readings the server may omit, so they say
                            "not reported" instead of a bare dash or a false "no". */}
                        Wake word:{" "}
                        <span className="font-mono text-foreground">
                          {configuredText(wake?.engine)}
                        </span>
                        {" · threshold "}
                        <span className="font-mono text-foreground">
                          {reportedText(wake?.threshold?.toString())}
                        </span>
                        {" · armed by default "}
                        {yesNo(wake?.armed_default)} (arming is always user-initiated in the UI)
                      </p>
                    ) : (
                      <p className="text-xs text-muted-foreground italic">
                        voice disabled (voice.enabled=false)
                      </p>
                    )}
                    <div className="space-y-1.5">
                      <span className="text-xs font-semibold uppercase tracking-wide text-muted-foreground">
                        Engine availability (observed)
                      </span>
                      {(["wake_word", "tts", "stt", "ocr", "vision", "image_gen"] as const).map(
                        (capability) => {
                          const rows = voiceReport.rows.filter(
                            (row) => row.capability === capability,
                          );
                          if (rows.length === 0) return null;
                          return (
                            <div key={capability} className="space-y-1">
                              <span className="text-xs text-foreground">
                                {capability.replace("_", " ")}
                              </span>
                              <div className="flex flex-wrap gap-1">
                                {rows.map((row) => (
                                  <span
                                    key={`${row.tier}-${row.engine}`}
                                    title={row.detail}
                                    className={`text-xs font-mono px-1.5 py-0.5 rounded border ${probeBadge(row.status)}`}
                                  >
                                    {row.tier} · {row.engine}: {row.status}
                                  </span>
                                ))}
                              </div>
                            </div>
                          );
                        },
                      )}
                    </div>
                    <p className="text-xs text-muted-foreground">{voiceReport.note}</p>
                  </div>
                )}
              </div>
            </SettingsCard>
          </SectionTabPanel>
        )}

        <ConfirmDialog
          open={confirmingUpdate}
          title={`Apply ${updateTarget}?`}
          description="Phoenix will restart and verify the checkout."
          confirmLabel="Apply update"
          onCancel={() => setConfirmingUpdate(false)}
          onConfirm={async () => {
            await applyUpdate();
            setConfirmingUpdate(false);
          }}
        />
      </div>
    </div>
  );
}
