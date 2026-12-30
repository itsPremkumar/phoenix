"use client";
import { Plus, RefreshCw, Trash2 } from "lucide-react";
import { useCallback, useEffect, useId, useState } from "react";
import { usePendingFeedback } from "@/components/hooks/use-pending-feedback";
import {
  PageHeader,
  PageTabs,
  pageTabIds,
  SettingsCard,
  StateBoundary,
} from "@/components/patterns";
import { ConfirmDialog } from "@/components/primitives/overlays/ConfirmDialog";
import { Btn, EmptyState, ErrorBox, Field, inputCls, Notice, SkeletonList } from "@/components/ui";
import {
  type CustomAgent,
  createAgent,
  deleteAgent,
  fetchUserProfile,
  listAgents,
  saveUserProfile,
  updateAgent,
} from "@/lib/agents";
import { AGENTS_API_DISABLED_VIEW, isAgentsApiDisabled, serverReason } from "@/lib/server-reasons";
import { useNoticeTimer } from "@/lib/use-notice";
import { buildSectionTabItems, selectSectionTab } from "./section-helpers";
import { SectionTabPanel } from "./section-tabs";

/**
 * The page's two real domains: the custom agents themselves, and the one
 * profile (USER.md) every custom agent reads.
 */
type AgentsTab = "agents" | "about";

const AGENTS_TABS: ReadonlyArray<{ id: AgentsTab; label: string }> = [
  { id: "agents", label: "Agents" },
  { id: "about", label: "About you" },
];

export function AgentsSection(props: { enabled: boolean | null }) {
  const [agents, setAgents] = useState<CustomAgent[]>([]);
  const [loading, setLoading, error, setError, notice, setNotice] = usePendingFeedback(true);
  const [form, setForm] = useState({ name: "", description: "", model: "", soul: "" });
  const [showForm, setShowForm] = useState(false);
  const [profile, setProfile] = useState("");
  const [profileLoaded, setProfileLoaded] = useState(false);
  // The two domains are navigated, not stacked: the agent list and its create
  // form on one tab, the shared USER.md profile on the other.
  const [tab, setTab] = useState<AgentsTab>("agents");
  // One id base for the strip and its panels, so every tab controls the panel
  // it really renders and every panel is named by its tab.
  const tabsBaseId = useId();
  /**
   * The Gateway answered the read with its own "this API is off" 403.
   *
   * `/features` can report the API enabled while the route itself refuses — a
   * stale feature read, or a Gateway restarted with `agents_api.enabled=false`
   * under the open page. Trusting the flag over the route would leave this
   * section claiming agents exist behind an error box, so the refusal wins and
   * is classified as the configuration state it is.
   */
  const [disabledByConfig, setDisabledByConfig] = useState(false);

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    setDisabledByConfig(false);
    try {
      const [a, p] = await Promise.all([listAgents(), fetchUserProfile()]);
      setAgents(a);
      if (p !== null) {
        setProfile(p);
        setProfileLoaded(true);
      }
    } catch (e) {
      if (isAgentsApiDisabled(e)) {
        setDisabledByConfig(true);
        setAgents([]);
      } else {
        setError(serverReason(e));
      }
    } finally {
      setLoading(false);
    }
  }, [setError, setLoading]);

  // A disabled section has nothing to load. The condition lives inside the
  // async boundary so the read starts without a synchronous state update.
  useEffect(() => {
    void (async () => {
      if (props.enabled) void load();
      else setLoading(false);
    })();
  }, [props.enabled, load, setLoading]);

  const { flash } = useNoticeTimer(setNotice, 4000);

  const onCreate = async () => {
    if (!form.name.trim()) {
      setError("Give the agent a name (letters, digits, hyphens).");
      return;
    }
    try {
      await createAgent({
        name: form.name.trim().toLowerCase(),
        description: form.description.trim(),
        ...(form.model.trim() ? { model: form.model.trim() } : {}),
        ...(form.soul.trim() ? { soul: form.soul.trim() } : {}),
      });
      setForm({ name: "", description: "", model: "", soul: "" });
      setShowForm(false);
      flash("Agent created.");
      await load();
    } catch (e) {
      setError(serverReason(e));
    }
  };

  /** Narrow a PageTabs selection back to the section's own tab union. */
  const selectTab = (id: string) => selectSectionTab(AGENTS_TABS, id, setTab);

  if (!props.enabled || disabledByConfig) {
    // `enabled` is tri-state, and a live 403 refusal counts as "off" too.
    // A failed `/features` read used to arrive as `false`, so an unreachable
    // Gateway was described as "switched off" with an instruction to edit
    // config.yaml — a diagnosis the server never made, aimed at a problem the
    // operator may not have. "Not reported" is the honest rendering of an
    // unanswered question.
    const notReported = props.enabled === null && !disabledByConfig;
    return (
      <div className="workspace-section flex-1 min-h-0 overflow-y-auto w-full">
        <div className="mx-auto max-w-6xl space-y-4 px-4 py-5 sm:px-6">
          <PageHeader
            title="Agents"
            description="Your own persistent personas — each with its own description, model and personality notes (soul). Chat with them by name."
          />
          <SettingsCard
            title="Custom agents"
            description="Build your own persistent personas with their own instructions."
          >
            <div className="py-3">
              <EmptyState
                title={
                  notReported
                    ? "Agent management status was not reported"
                    : AGENTS_API_DISABLED_VIEW.title
                }
                hint={
                  notReported
                    ? "The Gateway did not answer which capabilities are enabled, so Phoenix cannot tell whether this is on or off. Check the Gateway connection, then reload."
                    : AGENTS_API_DISABLED_VIEW.hint
                }
              />
            </div>
          </SettingsCard>
        </div>
      </div>
    );
  }

  const tabItems = buildSectionTabItems(AGENTS_TABS, {
    agents: loading || error !== null ? null : agents.length,
    about: null,
  });

  return (
    <div className="workspace-section flex-1 min-h-0 overflow-y-auto w-full">
      <div className="mx-auto max-w-6xl space-y-4 px-4 py-5 sm:px-6">
        <PageHeader
          title="Agents"
          description="Your own persistent personas — each with its own description, model and personality notes (soul). Chat with them by name."
          actions={
            <>
              <Btn variant="ghost" onClick={() => void load()}>
                <RefreshCw className="size-3.5" /> Refresh
              </Btn>
              <Btn
                onClick={() => {
                  // The create form lives on the Agents tab; opening it from
                  // the header must not leave it hidden behind another tab.
                  setTab("agents");
                  setShowForm((v) => !v);
                }}
              >
                <Plus className="size-3.5" /> New agent
              </Btn>
            </>
          }
          tabs={
            <PageTabs
              id={tabsBaseId}
              aria-label="Agents domains"
              items={tabItems}
              value={tab}
              onChange={selectTab}
              getPanelId={(tabId) => pageTabIds(tabsBaseId, tabId).panel}
            />
          }
        />

        {/* One error surface for both domains: the read and every action in
            this section report into the same server-reason sentence. */}
        {error && <ErrorBox message={error} onRetry={() => void load()} />}
        {notice && <Notice message={notice} />}

        <SectionTabPanel id="agents" active={tab === "agents"} baseId={tabsBaseId}>
          {showForm && (
            <SettingsCard
              title="New agent"
              footer={
                <div className="flex gap-2">
                  <Btn onClick={() => void onCreate()}>Create agent</Btn>
                  <Btn variant="ghost" onClick={() => setShowForm(false)}>
                    Cancel
                  </Btn>
                </div>
              }
            >
              <div className="space-y-3 py-3">
                <div className="grid grid-cols-1 sm:grid-cols-3 gap-3">
                  <Field label="Name" hint="Lowercase, hyphens ok.">
                    <input
                      value={form.name}
                      onChange={(e) => setForm({ ...form, name: e.target.value })}
                      placeholder="my-assistant"
                      className={`${inputCls} font-mono`}
                    />
                  </Field>
                  <Field label="Description">
                    <input
                      value={form.description}
                      onChange={(e) => setForm({ ...form, description: e.target.value })}
                      placeholder="What is it for?"
                      className={inputCls}
                    />
                  </Field>
                  <Field label="Model (optional)" hint="Leave blank for default.">
                    <input
                      value={form.model}
                      onChange={(e) => setForm({ ...form, model: e.target.value })}
                      placeholder="default"
                      className={`${inputCls} font-mono`}
                    />
                  </Field>
                </div>
                <Field
                  label="Personality notes (soul)"
                  hint="How should it behave? Tone, rules, style."
                >
                  <textarea
                    value={form.soul}
                    onChange={(e) => setForm({ ...form, soul: e.target.value })}
                    rows={3}
                    className={inputCls}
                    placeholder="You are concise, friendly…"
                  />
                </Field>
              </div>
            </SettingsCard>
          )}

          <SettingsCard title="Custom agents">
            <div className="py-3">
              <StateBoundary
                loading={loading}
                empty={!loading && error === null && agents.length === 0}
                emptyState={
                  <EmptyState title="No custom agents" hint="Create your first one above." />
                }
                skeleton={<SkeletonList rows={3} />}
              >
                <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
                  {agents.map((a) => (
                    <AgentCard
                      key={a.name}
                      agent={a}
                      onChanged={() => void load()}
                      onError={setError}
                    />
                  ))}
                </div>
              </StateBoundary>
            </div>
          </SettingsCard>
        </SectionTabPanel>

        <SectionTabPanel id="about" active={tab === "about"} baseId={tabsBaseId}>
          <SettingsCard
            title="About you (USER.md)"
            description="One profile injected into every custom agent — background, preferences, how to address you."
          >
            <div className="py-3">
              {/* The profile read shares `load` with the agent list, so its
                  skeleton waits on the same `loading` — but only until the
                  first answer, so a refresh never unmounts an edited draft. */}
              <StateBoundary
                loading={loading && !profileLoaded}
                skeleton={<SkeletonList rows={2} />}
              >
                <div className="space-y-3">
                  <textarea
                    aria-label="About you (USER.md)"
                    value={profile}
                    onChange={(e) => {
                      setProfile(e.target.value);
                      setProfileLoaded(true);
                    }}
                    rows={4}
                    placeholder="I am… I prefer…"
                    className={inputCls}
                  />
                  <Btn
                    onClick={() => {
                      void saveUserProfile(profile)
                        .then(() => flash("Profile saved."))
                        .catch((e) => setError(serverReason(e)));
                    }}
                    disabled={!profileLoaded && !profile}
                  >
                    Save profile
                  </Btn>
                </div>
              </StateBoundary>
            </div>
          </SettingsCard>
        </SectionTabPanel>
      </div>
    </div>
  );
}

function AgentCard(props: {
  agent: CustomAgent;
  onChanged: () => void;
  onError: (m: string) => void;
}) {
  const [editing, setEditing] = useState(false);
  const [desc, setDesc] = useState(props.agent.description);
  const [soul, setSoul] = useState(props.agent.soul);
  const [confirmingDelete, setConfirmingDelete] = useState(false);

  const save = async () => {
    try {
      await updateAgent(props.agent.name, { description: desc, soul });
      setEditing(false);
      props.onChanged();
    } catch (e) {
      props.onError(serverReason(e));
    }
  };

  return (
    <div className="rounded-xl border border-border/60 bg-card p-3.5">
      <p className="text-sm font-semibold font-mono">
        {props.agent.display_name || props.agent.name}
      </p>
      {!editing ? (
        <>
          <p className="text-xs text-muted-foreground mt-1">
            {props.agent.description || "No description."}
          </p>
          {props.agent.model && (
            <p className="text-xs font-mono text-muted-foreground mt-1">
              model: {props.agent.model}
            </p>
          )}
          {props.agent.soul && (
            <p className="text-xs text-muted-foreground mt-1.5 line-clamp-3 whitespace-pre-wrap">
              {props.agent.soul}
            </p>
          )}
          <div className="flex gap-2 mt-2.5">
            <Btn
              variant="ghost"
              onClick={() => {
                setDesc(props.agent.description);
                setSoul(props.agent.soul);
                setEditing(true);
              }}
            >
              Edit
            </Btn>
            <Btn variant="danger" onClick={() => setConfirmingDelete(true)}>
              <Trash2 className="size-3.5" /> Delete
            </Btn>
          </div>
        </>
      ) : (
        <div className="space-y-2 mt-2">
          <Field label="Description">
            <input value={desc} onChange={(e) => setDesc(e.target.value)} className={inputCls} />
          </Field>
          <Field label="Personality notes (soul)">
            <textarea
              value={soul}
              onChange={(e) => setSoul(e.target.value)}
              rows={3}
              className={inputCls}
            />
          </Field>
          <div className="flex gap-2">
            <Btn onClick={() => void save()}>Save</Btn>
            <Btn variant="ghost" onClick={() => setEditing(false)}>
              Cancel
            </Btn>
          </div>
        </div>
      )}
      <ConfirmDialog
        open={confirmingDelete}
        onCancel={() => setConfirmingDelete(false)}
        onConfirm={async () => {
          try {
            await deleteAgent(props.agent.name);
          } catch (e) {
            // Keep the dialog open on failure and show the same server reason
            // the section-level error box uses.
            throw new Error(serverReason(e));
          }
          setConfirmingDelete(false);
          props.onChanged();
        }}
        title="Delete agent"
        description={`Delete "${props.agent.name}" and all its files? This cannot be undone.`}
        confirmLabel="Delete agent"
        destructive
      />
    </div>
  );
}
