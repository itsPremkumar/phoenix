"use client";
import { PlugZap, RefreshCw, Unplug } from "lucide-react";
import type React from "react";
import { useCallback, useRef, useState } from "react";
import { useInitialLoad } from "@/components/hooks/use-initial-load";
import { PageHeader, PageTabs, SettingsCard, SettingsRow } from "@/components/patterns";
import { ConfirmDialog } from "@/components/primitives/overlays/ConfirmDialog";
import { Badge, Btn, EmptyState, ErrorBox, Notice } from "@/components/ui";
import {
  activateChannel,
  type ChannelProvider,
  type ChannelProviderCatalog,
  channelStatus,
  connectProvider,
  disconnectConnection,
  larkStatus,
  listConnections,
  listProviders,
  restartChannel,
  saveChannelRuntimeConfig,
} from "@/lib/channels";
import { errMsg } from "@/lib/http";
import { useNoticeTimer } from "@/lib/use-notice";
import { SectionReadBoundary } from "./SectionReadBoundary";
import { SectionTabPanel } from "./SectionTabPanel";
import { buildSectionTabItems, sectionTabLabel, selectSectionTab } from "./section-helpers";

/** The page's real domains: the roster, the connectable apps, the live links, the Lark status. */
type ChannelsTab = "roster" | "apps" | "links" | "lark";

const CHANNELS_TABS: ReadonlyArray<{ id: ChannelsTab; label: string }> = [
  { id: "roster", label: "Channel roster" },
  { id: "apps", label: "Chat apps" },
  { id: "links", label: "Active links" },
  { id: "lark", label: "Feishu / Lark" },
];

export function ChannelsSection() {
  const [channels, setChannels] = useState<
    Array<{ name: string; enabled: boolean; connected: boolean; status: string }>
  >([]);
  const [providerCatalog, setProviderCatalog] = useState<ChannelProviderCatalog>({
    enabled: null,
    providers: [],
  });
  const providers = providerCatalog.providers;
  const [connections, setConnections] = useState<
    Array<{ id: string; provider: string; label: string; status: string }>
  >([]);
  const [lark, setLark] = useState<Record<string, unknown> | null>(null);
  const [loading, setLoading] = useState(true);
  /** One entry per domain whose last read failed; each tab renders its own. */
  const [readErrors, setReadErrors] = useState<Partial<Record<ChannelsTab, string>>>({});
  /** A failed action, kept apart from a failed read so it never blanks a panel. */
  const [actionError, setActionError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [connectInfo, setConnectInfo] = useState<string | null>(null);
  /** The connection staged for unlinking; the ConfirmDialog owns the decision. */
  const [pendingUnlink, setPendingUnlink] = useState<string | null>(null);
  // The page's domains, navigated by PageTabs. The roster opens first because
  // it is the one read that says what this install already has.
  const [tab, setTab] = useState<ChannelsTab>("roster");

  const load = useCallback(async () => {
    setLoading(true);
    setActionError(null);
    // Four independent domains, so each settles on its own: one rejected
    // route records its reason on its own tab instead of blanking the other
    // three. `allSettled` never rejects, which is the point.
    const [c, p, con, l] = await Promise.allSettled([
      channelStatus(),
      listProviders(),
      listConnections(),
      larkStatus(),
    ]);
    const failed: Partial<Record<ChannelsTab, string>> = {};
    if (c.status === "fulfilled") setChannels(c.value);
    else failed.roster = errMsg(c.reason);
    if (p.status === "fulfilled") setProviderCatalog(p.value);
    else failed.apps = errMsg(p.reason);
    if (con.status === "fulfilled") setConnections(con.value);
    else failed.links = errMsg(con.reason);
    if (l.status === "fulfilled") setLark(l.value);
    else failed.lark = errMsg(l.reason);
    setReadErrors(failed);
    setLoading(false);
  }, []);

  useInitialLoad(load);

  const { flash } = useNoticeTimer(setNotice, 4000);

  // Every mutating control in this section is disabled while ITS OWN request is
  // in flight, keyed by action so one control's request never freezes the rest
  // of the page. The connect POST is the sharp one — it mints a pairing code
  // server-side, so an unguarded double-click left two connect attempts behind.
  // The ref is the synchronous lock (no re-render is guaranteed between two
  // clicks); the state copy is what the controls render from.
  const busyRef = useRef<Record<string, true>>({});
  const [busyActions, setBusyActions] = useState<Record<string, true>>({});
  const isBusy = (key: string) => busyActions[key] === true;
  const busyKey = (action: string, id: string) => `${action}:${id}`;
  /** Take the lock for one action; false when that same action is running. */
  const beginAction = (key: string): boolean => {
    if (busyRef.current[key]) return false;
    busyRef.current = { ...busyRef.current, [key]: true };
    setBusyActions(busyRef.current);
    return true;
  };
  const endAction = (key: string) => {
    if (!busyRef.current[key]) return;
    const next = { ...busyRef.current };
    delete next[key];
    busyRef.current = next;
    setBusyActions(next);
  };

  /** Run a mutating action under its own busy lock, then reload on success. */
  const runAction = async (key: string, work: () => Promise<void>) => {
    if (!beginAction(key)) return;
    try {
      await work();
      await load();
    } catch (e) {
      setActionError(errMsg(e));
    } finally {
      endAction(key);
    }
  };

  const onActivate = async (providerId: string) =>
    runAction(busyKey("activate", providerId), async () => {
      const res = await activateChannel(providerId);
      const health = typeof res["health"] === "string" ? res["health"] : "unknown";
      flash(
        res["health"] === "unavailable"
          ? "Adapter registered but unhealthy — check the credentials."
          : `Adapter live (health: ${health}). Delivery starts immediately.`,
      );
    });

  const onConnect = async (providerId: string) =>
    runAction(busyKey("connect", providerId), async () => {
      const res = await connectProvider(providerId);
      const url =
        typeof res["url"] === "string"
          ? res["url"]
          : typeof res["auth_url"] === "string"
            ? res["auth_url"]
            : null;
      const code =
        typeof res["code"] === "string"
          ? res["code"]
          : typeof res["pairing_code"] === "string"
            ? res["pairing_code"]
            : null;
      setConnectInfo(
        url
          ? `Open this link to finish connecting: ${url}`
          : code
            ? `Enter this code in the app: ${code}`
            : "Follow the provider's instructions, then refresh this page.",
      );
    });

  const onRestart = async (name: string) =>
    runAction(busyKey("restart", name), async () => {
      flash(await restartChannel(name));
    });

  const onDisconnect = async (connectionId: string) =>
    runAction(busyKey("unplug", connectionId), async () => {
      // Success is confirmed by the re-read, not painted optimistically: a 2xx
      // on the DELETE is followed by load() so the list reflects the server.
      await disconnectConnection(connectionId);
    });

  // Runtime credentials live here because the backend runtime-config route
  // does: the catalog read carries both the field specs and the current
  // (masked) values, so this form never invents a field the server would not
  // accept, and a secret left as shown is posted back masked and reused.
  const [configuringId, setConfiguringId] = useState<string | null>(null);
  const [configValues, setConfigValues] = useState<Record<string, string>>({});

  const openConfigure = (p: ChannelProvider) => {
    const opening = configuringId !== p.id;
    setConfiguringId(opening ? p.id : null);
    if (opening) {
      setActionError(null);
      setConfigValues({ ...p.credentialValues });
    }
  };

  const onSaveRuntimeConfig = async (p: ChannelProvider) =>
    runAction(busyKey("configure", p.id), async () => {
      const saved = await saveChannelRuntimeConfig(p.id, configValues);
      const label = p.name || p.id;
      flash(
        saved.configured
          ? `${label} credentials saved.`
          : `${label} credentials saved, but the provider still reports itself as not linked.`,
      );
      setConfiguringId(null);
    });

  const runningChannels = channels.filter((c) => c.connected).length;

  /* A count appears only when its read actually answered: an absent list is not
     a count of zero, and a stale count beside a failed read is not one either.
     The check is per domain, so one failed route no longer blanks the others. */
  const domainAnswered = (domain: ChannelsTab) => !loading && readErrors[domain] === undefined;
  const tabCounts: Record<ChannelsTab, number | null> = {
    roster: domainAnswered("roster") ? channels.length : null,
    apps: domainAnswered("apps") ? providers.length : null,
    links: domainAnswered("links") ? connections.length : null,
    lark: null,
  };
  const tabItems = buildSectionTabItems(CHANNELS_TABS, tabCounts);

  /** Narrow a PageTabs selection back to the section's own tab union. */
  const selectTab = (id: string) => selectSectionTab(CHANNELS_TABS, id, setTab);

  const retry = () => {
    void load();
  };

  /*
   * One read per domain, so each domain gets the same four honest states
   * rather than one page-wide early return. A panel whose data already
   * arrived keeps showing it when a later refresh fails; the page-level error
   * box carries that failure, and the boundary shows it in place of an empty
   * state only when this domain has nothing to show.
   */
  const readBoundary = (opts: {
    domain: ChannelsTab;
    hasData: boolean;
    empty?: boolean;
    emptyState?: React.ReactNode;
    skeletonRows?: number;
    children: React.ReactNode;
  }) => (
    <SectionReadBoundary
      loading={loading}
      hasData={opts.hasData}
      error={readErrors[opts.domain] ?? null}
      empty={readErrors[opts.domain] === undefined && (opts.empty ?? false)}
      emptyState={opts.emptyState}
      skeletonRows={opts.skeletonRows}
      onRetry={retry}
    >
      {opts.children}
    </SectionReadBoundary>
  );

  const failedDomains = Object.keys(readErrors) as ChannelsTab[];

  return (
    <div className="workspace-section flex-1 min-h-0 overflow-y-auto w-full">
      <div className="mx-auto max-w-6xl space-y-4 px-4 py-5 sm:px-6">
        <PageHeader
          title="Channels"
          description="Talk to the agent from Telegram, Slack, Discord, Feishu and more."
          actions={
            <Btn variant="ghost" onClick={() => void load()}>
              <RefreshCw className="size-3.5" /> Refresh
            </Btn>
          }
          tabs={
            <PageTabs
              aria-label="Channel domains"
              items={tabItems}
              value={tab}
              onChange={selectTab}
              variant="underline"
            />
          }
        />

        {failedDomains.length > 0 && (
          <ErrorBox
            message={`Some reads failed: ${failedDomains.map((domain) => `${sectionTabLabel(CHANNELS_TABS, domain)} (${readErrors[domain]})`).join("; ")}`}
            onRetry={() => void load()}
          />
        )}
        {actionError && <ErrorBox message={actionError} />}
        {notice && <Notice message={notice} />}
        {connectInfo && <Notice message={connectInfo} />}

        {/* ── Channel roster ──────────────────────────────────────────── */}
        <SectionTabPanel label="Channel roster" active={tab === "roster"} className="space-y-4">
          <SettingsCard
            title="Channel roster"
            description="What the Gateway knows about each chat channel and whether it is running."
          >
            <div className="py-3 space-y-2">
              {readBoundary({
                domain: "roster",
                hasData: channels.length > 0,
                skeletonRows: 4,
                children: (
                  <>
                    {/* The heading counted EVERY channel the Gateway knows about, so a
                        default install — 10 channels, all `enabled:false, running:false`
                        — read "Running channels (10)". The count and the claim are now
                        separate, and a zero-running roster says so. */}
                    <p className="text-xs font-semibold">
                      Channels ({channels.length}) — {runningChannels} running
                    </p>
                    {channels.length === 0 ? (
                      <p className="text-xs text-agent-ink-secondary">
                        The Gateway reports no channels at all. Connect a provider below.
                      </p>
                    ) : runningChannels === 0 ? (
                      <p className="text-xs text-agent-ink-secondary">
                        None of these {channels.length} channels is running. Enable one in{" "}
                        <code>config.yaml</code> to receive messages there.
                      </p>
                    ) : null}
                    {channels.length > 0 && (
                      <div className="divide-y divide-agent-line-subtle">
                        {channels.map((c) => (
                          <SettingsRow key={c.name} label={c.name}>
                            <div className="flex items-center gap-2">
                              <Badge tone={c.connected ? "green" : c.enabled ? "amber" : "gray"}>
                                {c.connected
                                  ? "connected"
                                  : c.enabled
                                    ? c.status || "enabled"
                                    : "off"}
                              </Badge>
                              <Btn
                                variant="ghost"
                                disabled={isBusy(busyKey("restart", c.name))}
                                onClick={() => void onRestart(c.name)}
                              >
                                {isBusy(busyKey("restart", c.name)) ? "Restarting…" : "Restart"}
                              </Btn>
                            </div>
                          </SettingsRow>
                        ))}
                      </div>
                    )}
                  </>
                ),
              })}
            </div>
          </SettingsCard>
        </SectionTabPanel>

        {/* ── Chat apps ───────────────────────────────────────────────── */}
        <SectionTabPanel label="Chat apps" active={tab === "apps"} className="space-y-4">
          <SettingsCard
            title="Chat apps"
            description="Connect an app below — some need a code or a browser confirmation."
          >
            <div className="py-3 space-y-3">
              <p className="text-xs font-semibold">Connect a chat app ({providers.length})</p>
              {readBoundary({
                domain: "apps",
                hasData: providers.length > 0,
                empty: providers.length === 0,
                // `enabled: false` from GET /channels/providers is the reason the
                // provider list is empty (the backend filters the catalog to the
                // enabled ones), so an empty list while the switch is off means
                // "switched off", not "nothing to connect".
                emptyState:
                  providerCatalog.enabled === false ? (
                    <EmptyState
                      title="Channel connections are switched off"
                      hint="The Gateway reports channel_connections as disabled, which is why no chat apps are listed. Turn the subsystem on in config.yaml to connect one."
                    />
                  ) : (
                    <EmptyState
                      title="No providers listed"
                      hint={
                        providerCatalog.enabled === null
                          ? "The Gateway did not report whether channel connections are enabled, and listed no connectable chat apps."
                          : "The server did not return connectable chat apps."
                      }
                    />
                  ),
                skeletonRows: 3,
                children: (
                  <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
                    {providers.map((p) => (
                      <div
                        key={p.id}
                        className="rounded-xl border border-agent-line-subtle bg-agent-surface-raised/40 p-3"
                      >
                        <div className="flex items-center gap-2">
                          <p className="text-xs font-semibold flex-1">{p.name || p.id}</p>
                          <Badge tone={p.configured ? "green" : "gray"}>
                            {p.configured ? "linked" : "not linked"}
                          </Badge>
                        </div>
                        {p.description && (
                          <p className="text-xs text-agent-ink-secondary mt-1 line-clamp-2">
                            {p.description}
                          </p>
                        )}
                        <div className="mt-2 flex flex-wrap items-center gap-2">
                          <Btn
                            variant="ghost"
                            onClick={() => void onConnect(p.id)}
                            disabled={p.connectable === false || isBusy(busyKey("connect", p.id))}
                            title={
                              p.connectable === false
                                ? (p.unavailableReason ??
                                  "The server reports this provider cannot connect.")
                                : undefined
                            }
                          >
                            <PlugZap className="size-3.5" />{" "}
                            {isBusy(busyKey("connect", p.id))
                              ? "Connecting…"
                              : p.configured
                                ? "Reconnect"
                                : "Connect"}
                          </Btn>
                          {p.configured ? (
                            <Btn
                              variant="ghost"
                              onClick={() => void onActivate(p.id)}
                              disabled={isBusy(busyKey("activate", p.id))}
                            >
                              {isBusy(busyKey("activate", p.id)) ? "Activating…" : "Activate now"}
                            </Btn>
                          ) : null}
                          {p.credentialFields.length > 0 && (
                            <button
                              type="button"
                              className="text-xs underline decoration-agent-line-default underline-offset-2 hover:text-agent-ink-primary text-agent-ink-secondary"
                              onClick={() => openConfigure(p)}
                            >
                              {configuringId === p.id
                                ? "Hide credentials"
                                : p.configured
                                  ? "Edit credentials"
                                  : "Add credentials"}
                            </button>
                          )}
                        </div>
                        {p.connectable === false && (
                          <p className="mt-1.5 text-xs text-agent-ink-secondary">
                            Cannot connect: {p.unavailableReason ?? "the server did not say why"}
                          </p>
                        )}
                        {configuringId === p.id && (
                          <form
                            className="mt-2 space-y-2 border-t border-agent-line-subtle pt-2"
                            onSubmit={(e) => {
                              e.preventDefault();
                              void onSaveRuntimeConfig(p);
                            }}
                          >
                            {p.credentialFields.map((f) => (
                              <label key={f.name} className="block text-xs">
                                <span className="text-agent-ink-secondary">
                                  {f.label}
                                  {f.required ? "" : " (optional)"}
                                </span>
                                <input
                                  type={f.type === "password" ? "password" : "text"}
                                  className="mt-0.5 w-full rounded-lg border border-agent-line-default bg-agent-surface-canvas px-2 py-1 text-xs text-agent-ink-primary"
                                  value={configValues[f.name] ?? ""}
                                  autoComplete="off"
                                  onChange={(e) =>
                                    setConfigValues((cur) => ({ ...cur, [f.name]: e.target.value }))
                                  }
                                />
                              </label>
                            ))}
                            <div className="flex flex-wrap items-center gap-2">
                              <Btn
                                type="submit"
                                variant="primary"
                                disabled={isBusy(busyKey("configure", p.id))}
                              >
                                {isBusy(busyKey("configure", p.id))
                                  ? "Saving…"
                                  : "Save credentials"}
                              </Btn>
                              <span className="text-xs text-agent-ink-secondary">
                                Stored on the Gateway. A field left as shown keeps its saved value.
                              </span>
                            </div>
                          </form>
                        )}
                      </div>
                    ))}
                  </div>
                ),
              })}
            </div>
          </SettingsCard>
        </SectionTabPanel>

        {/* ── Active links ────────────────────────────────────────────── */}
        <SectionTabPanel label="Active links" active={tab === "links"} className="space-y-4">
          <SettingsCard
            title="Active links"
            description="Connections the Gateway currently holds open for this install."
          >
            <div className="py-3">
              {readBoundary({
                domain: "links",
                hasData: connections.length > 0,
                empty: connections.length === 0,
                emptyState: (
                  <EmptyState
                    title="No active links"
                    hint="Connect a chat app from the Chat apps tab; a finished connection appears here."
                  />
                ),
                skeletonRows: 2,
                children: (
                  <div className="divide-y divide-agent-line-subtle">
                    {connections.map((c) => (
                      <SettingsRow key={c.id} label={c.label || c.provider}>
                        <div className="flex items-center gap-2">
                          <Badge tone="blue">{c.status || c.provider}</Badge>
                          <button
                            type="button"
                            // A second DELETE for a link the server already removed 404s,
                            // so the unlink is guarded like the other mutations.
                            disabled={isBusy(busyKey("unplug", c.id))}
                            onClick={() => setPendingUnlink(c.id)}
                            className="p-1.5 rounded-lg hover:bg-agent-surface-raised text-agent-ink-secondary hover:text-destructive disabled:opacity-40"
                            aria-label="Remove link"
                          >
                            <Unplug className="size-3.5" />
                          </button>
                        </div>
                      </SettingsRow>
                    ))}
                  </div>
                ),
              })}
            </div>
          </SettingsCard>
        </SectionTabPanel>

        {/* ── Feishu / Lark ───────────────────────────────────────────── */}
        <SectionTabPanel label="Feishu / Lark" active={tab === "lark"} className="space-y-4">
          <SettingsCard
            title="Feishu / Lark"
            description="The status the Gateway reported for the Feishu / Lark channel."
          >
            <div className="py-3">
              {readBoundary({
                domain: "lark",
                hasData: lark !== null,
                empty: lark === null,
                emptyState: (
                  <EmptyState
                    title="Feishu / Lark status not reported"
                    hint="The Gateway returned no status for this channel."
                  />
                ),
                skeletonRows: 2,
                children: lark ? (
                  <pre className="text-xs font-mono whitespace-pre-wrap rounded-xl bg-agent-surface-raised p-3 text-agent-ink-primary">
                    {JSON.stringify(lark, null, 2).slice(0, 2000)}
                  </pre>
                ) : null,
              })}
            </div>
          </SettingsCard>
        </SectionTabPanel>
      </div>

      <ConfirmDialog
        open={pendingUnlink !== null}
        onCancel={() => setPendingUnlink(null)}
        onConfirm={async () => {
          const id = pendingUnlink;
          if (!id) return;
          await onDisconnect(id);
          setPendingUnlink(null);
        }}
        title="Remove this link?"
        confirmLabel="Remove link"
        destructive
      />
    </div>
  );
}
