"use client";

// A separate Alpha Network workspace session. It intentionally does not reuse
// the local bot/group-chat surfaces: those describe agents inside one Gateway,
// while this view describes independently installed Alpha peers and delivery
// receipts across the free local-first network.

import {
  Activity,
  Check,
  CircleDot,
  Copy,
  Link2,
  MessageSquare,
  Network,
  Plus,
  RefreshCw,
  Search,
  Send,
  ShieldCheck,
  X,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useState } from "react";
import {
  PageHeader,
  PageTabs,
  SettingsCard,
  SettingsRow,
  StateBoundary,
} from "@/components/patterns";
import { ConfirmDialog } from "@/components/primitives/overlays/ConfirmDialog";
import { PeerConnectPanel } from "@/components/sections/PeerConnectPanel";
import {
  Badge,
  Btn,
  EmptyState,
  ErrorBox,
  Field,
  inputCls,
  Notice,
  SkeletonList,
} from "@/components/ui";
import { optStr } from "@/lib/api-envelope";
import { errMsg } from "@/lib/http";
import {
  createPeerConversation,
  discoverPeers,
  fetchPeerNetworkStatus,
  listPeerConversations,
  listPeerMessages,
  listPeers,
  markPeerMessageRead,
  type Peer,
  type PeerConversation,
  type PeerConversationMode,
  type PeerMessage,
  type PeerNetworkStatus,
  pairPeer,
  publishPeerCardToGitHub,
  rotatePairingCode,
  sendPeerMessage,
  setPeerTrust,
} from "@/lib/peer-network";
import { endpoints } from "@/lib/phoenix/endpoints";
import { pollWhileVisible } from "@/lib/visibility";
import { SectionTabPanel } from "./SectionTabPanel";
import { pickSectionTab } from "./section-tabs";

const MODES: Array<{ value: PeerConversationMode; label: string; hint: string }> = [
  { value: "direct", label: "One-to-one", hint: "Two participants" },
  { value: "one_to_many", label: "One-to-many", hint: "One sender, many recipients" },
  { value: "many_to_one", label: "Many-to-one", hint: "Many senders, one target" },
  { value: "many_to_many", label: "Many-to-many", hint: "Shared group conversation" },
  { value: "broadcast", label: "Broadcast", hint: "Fan out to selected peers" },
];

/** The page's real domains, in the order the tab strip shows them. */
type PeerTab = "network" | "connect" | "peers" | "sessions";

const PEER_TABS: ReadonlyArray<{ id: PeerTab; label: string }> = [
  { id: "network", label: "Network" },
  { id: "connect", label: "Connect" },
  { id: "peers", label: "Peers" },
  { id: "sessions", label: "Sessions" },
];

function peerLabel(peer: Peer): string {
  return peer.name || peer.agent_id;
}

function trustTone(trust: string): "green" | "amber" | "red" | "gray" {
  if (trust === "paired") return "green";
  if (trust === "blocked") return "red";
  if (trust === "discovered") return "amber";
  return "gray";
}

function discoveryTone(value: unknown): "green" | "amber" | "red" | "gray" {
  if (value === true) return "green";
  if (value === false) return "amber";
  return "gray";
}

function fieldValue(record: unknown, key: string): unknown {
  return record && typeof record === "object"
    ? (record as Record<string, unknown>)[key]
    : undefined;
}

export function PeerNetworkSection() {
  const [status, setStatus] = useState<PeerNetworkStatus | null>(null);
  const [peers, setPeers] = useState<Peer[]>([]);
  const [conversations, setConversations] = useState<PeerConversation[]>([]);
  const [messages, setMessages] = useState<PeerMessage[]>([]);
  const [selectedConversationId, setSelectedConversationId] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [refreshing, setRefreshing] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  /**
   * A failed operator action (clipboard, mark-read), kept apart from `error`:
   * the page error's Retry re-reads the whole network, which is not the
   * action that failed.
   */
  const [actionError, setActionError] = useState<{
    message: string;
    retry: (() => void) | null;
  } | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [showPairingCode, setShowPairingCode] = useState(false);
  const [search, setSearch] = useState("");
  const [pairForm, setPairForm] = useState({
    endpoint: "",
    pairing_code: "",
    expected_agent_id: "",
  });
  const [conversationForm, setConversationForm] = useState({
    title: "Phoenix peer room",
    mode: "many_to_many" as PeerConversationMode,
    participants: [] as string[],
  });
  const [messageText, setMessageText] = useState("");
  /** Destructive/gated actions staged for the ConfirmDialog. */
  const [confirmPublish, setConfirmPublish] = useState(false);
  const [confirmRotate, setConfirmRotate] = useState(false);

  /** Which domain is on screen. Network opens first: it answers "what is this installation". */
  const [tab, setTab] = useState<PeerTab>("network");

  const refresh = useCallback(async (quiet = false) => {
    if (!quiet) setRefreshing(true);
    try {
      const [nextStatus, nextPeers, nextConversations] = await Promise.all([
        fetchPeerNetworkStatus(),
        listPeers(),
        listPeerConversations(),
      ]);
      setStatus(nextStatus);
      setPeers(nextPeers);
      setConversations(nextConversations);
      setError(null);
    } catch (cause) {
      setError(errMsg(cause));
    } finally {
      setLoading(false);
      if (!quiet) setRefreshing(false);
    }
  }, []);

  useEffect(
    () =>
      pollWhileVisible(
        () => {
          void refresh();
        },
        () => {
          void refresh(true);
        },
        7000,
      ),
    [refresh],
  );

  /**
   * A successful connect re-reads the roster from the Gateway rather than
   * inserting the redeem response's copy of the peer.
   *
   * That response is an allowlisted projection taken during the pairing call; the
   * authoritative list is what the server read returns afterwards. Splicing the
   * projection in would briefly render a peer state built from a snapshot taken
   * before the write, and a later disagreement with the real roster would have to
   * walk it back.
   */
  const handleConnected = useCallback(() => {
    void refresh(true);
  }, [refresh]);

  const loadMessages = useCallback(async (conversationId: string) => {
    try {
      setMessages(await listPeerMessages(conversationId));
      setError(null);
    } catch (cause) {
      setError(errMsg(cause));
    }
  }, []);

  // With no conversation selected there is nothing to show: clear during
  // render (React's derived-state pattern) instead of from an effect.
  if (!selectedConversationId && messages.length > 0) setMessages([]);

  useEffect(() => {
    if (!selectedConversationId) return;
    // External read: the loader updates state only after the API answers.
    void (async () => {
      await loadMessages(selectedConversationId);
    })();
  }, [loadMessages, selectedConversationId]);

  const selectedConversation = useMemo(
    () =>
      conversations.find(
        (conversation) => conversation.conversation_id === selectedConversationId,
      ) ?? null,
    [conversations, selectedConversationId],
  );

  const filteredPeers = useMemo(() => {
    const needle = search.trim().toLowerCase();
    if (!needle) return peers;
    return peers.filter((peer) =>
      [peer.agent_id, peer.name, peer.description, ...peer.capabilities].some((value) =>
        String(value).toLowerCase().includes(needle),
      ),
    );
  }, [peers, search]);

  const runBusy = async (fn: () => Promise<void>) => {
    setBusy(true);
    try {
      await fn();
    } catch (cause) {
      setError(errMsg(cause));
    } finally {
      setBusy(false);
    }
  };

  const runDiscover = () =>
    runBusy(async () => {
      const discovered = await discoverPeers();
      setPeers(discovered);
      setNotice(
        `Discovery pass completed. The Gateway reported ${discovered.length} peer${discovered.length === 1 ? "" : "s"}.`,
      );
      setError(null);
    });

  const runPublishGitHub = () =>
    runBusy(async () => {
      await publishPeerCardToGitHub();
      setNotice("Agent Card published to the configured free GitHub rendezvous repository.");
      setError(null);
    });

  const runPair = async () => {
    if (!pairForm.endpoint.trim() || !pairForm.pairing_code.trim()) return;
    await runBusy(async () => {
      const peer = await pairPeer({
        endpoint: pairForm.endpoint.trim(),
        pairing_code: pairForm.pairing_code.trim(),
        expected_agent_id: pairForm.expected_agent_id.trim() || null,
      });
      setNotice(`Paired with ${peerLabel(peer)}. The credential stays out of the Agent Card.`);
      setPairForm({ endpoint: "", pairing_code: "", expected_agent_id: "" });
      await refresh(true);
    });
  };

  const runTrust = (peer: Peer, trust: "blocked" | "discovered") =>
    runBusy(async () => {
      await setPeerTrust(peer.agent_id, trust);
      setNotice(`${peerLabel(peer)} is now marked ${trust}.`);
      await refresh(true);
    });

  const runRotateCode = () =>
    runBusy(async () => {
      await rotatePairingCode();
      setNotice("Pairing code rotated. Pair each peer again before sending messages.");
      await refresh(true);
    });

  const toggleParticipant = (agentId: string) => {
    setConversationForm((form) => ({
      ...form,
      participants: form.participants.includes(agentId)
        ? form.participants.filter((item) => item !== agentId)
        : [...form.participants, agentId],
    }));
  };

  const runCreateConversation = async () => {
    if (conversationForm.participants.length === 0) return;
    await runBusy(async () => {
      const conversation = await createPeerConversation({
        title: conversationForm.title,
        mode: conversationForm.mode,
        participants: conversationForm.participants,
      });
      setConversations((current) => [
        conversation,
        ...current.filter((item) => item.conversation_id !== conversation.conversation_id),
      ]);
      setSelectedConversationId(conversation.conversation_id);
      setNotice(`Conversation created: ${conversation.title}.`);
      setError(null);
    });
  };

  const runSend = async () => {
    if (!selectedConversationId || !messageText.trim()) return;
    await runBusy(async () => {
      const sent = await sendPeerMessage({
        conversation_id: selectedConversationId,
        text: messageText.trim(),
        kind: "chat",
      });
      setMessages((current) => [
        ...current.filter((item) => item.message_id !== sent.message_id),
        sent,
      ]);
      setMessageText("");
      setNotice(`Message ${sent.status}. Delivery receipts are shown per recipient.`);
      setError(null);
    });
  };

  const runRead = async (message: PeerMessage) => {
    if (message.direction !== "inbound" || message.read_at) return;
    setActionError(null);
    try {
      const updated = await markPeerMessageRead(message.message_id);
      setMessages((current) =>
        current.map((item) => (item.message_id === updated.message_id ? updated : item)),
      );
    } catch (cause) {
      setActionError({
        message: `Could not mark the message read: ${errMsg(cause)}`,
        retry: () => void runRead(message),
      });
    }
  };

  const copyPairingCode = async () => {
    if (!status?.pairing_code) return;
    setActionError(null);
    try {
      await navigator.clipboard.writeText(status.pairing_code);
      setNotice("Pairing code copied. Share it only through a channel you trust.");
    } catch {
      setActionError({
        message: "The browser did not allow clipboard access; reveal and copy the code manually.",
        retry: () => void copyPairingCode(),
      });
    }
  };

  /* A count appears only after the roster read answered once: an absent list is
     not a count of zero, and `status` is set by the same successful refresh. */
  const tabItems = PEER_TABS.map((item) => ({
    id: item.id,
    label: item.label,
    count:
      status === null
        ? null
        : item.id === "peers"
          ? peers.length
          : item.id === "sessions"
            ? conversations.length
            : null,
  }));

  /** Narrow a PageTabs selection back to the section's own tab union. */
  const selectTab = (id: string) => {
    const next = pickSectionTab(PEER_TABS, id);
    if (next) setTab(next);
  };

  return (
    <div className="workspace-section flex-1 min-h-0 overflow-y-auto w-full">
      <div className="mx-auto max-w-6xl space-y-4 px-4 py-5 sm:px-6">
        <PageHeader
          title="Phoenix Network"
          description="A separate peer-to-peer session for connecting, discovering, and messaging other Phoenix installations, where discovery does not grant access and connecting is explicit."
          actions={
            <>
              <Btn variant="ghost" onClick={() => void refresh()} disabled={refreshing}>
                <RefreshCw className={`size-3.5 ${refreshing ? "animate-spin" : ""}`} /> Refresh
              </Btn>
              <Btn onClick={() => void runDiscover()} disabled={busy}>
                <RadioIcon /> Discover LAN peers
              </Btn>
              {status &&
                fieldValue(status.discovery, "github") &&
                fieldValue(status.discovery["github"] as Record<string, unknown>, "writable") ===
                  true && (
                  <Btn variant="ghost" onClick={() => setConfirmPublish(true)} disabled={busy}>
                    <Link2 className="size-3.5" /> Publish card
                  </Btn>
                )}
            </>
          }
          tabs={
            <PageTabs
              aria-label="Phoenix Network domains"
              items={tabItems}
              value={tab}
              onChange={selectTab}
              variant="underline"
            />
          }
        />

        {notice && <Notice message={notice} />}
        {actionError && (
          <ErrorBox
            message={`Phoenix Network action: ${actionError.message}`}
            onRetry={actionError.retry ?? undefined}
          />
        )}
        {error && <ErrorBox message={`Phoenix Network: ${error}`} onRetry={() => void refresh()} />}

        {/* ── Network ─────────────────────────────────────────────────── */}
        <SectionTabPanel label="Network" active={tab === "network"} className="space-y-4">
          <SettingsCard
            title="This installation"
            description="The identity the Gateway reported for this peer plane."
          >
            <div className="py-3">
              <StateBoundary
                loading={loading && status === null}
                error={status === null ? error : null}
                onRetry={() => void refresh()}
                skeleton={
                  <div className="space-y-2">
                    <p className="text-xs text-muted-foreground">
                      Discovering independently installed Phoenix peers over free local-first
                      transports.
                    </p>
                    <SkeletonList rows={3} />
                  </div>
                }
              >
                {status && (
                  <div className="space-y-1 text-xs">
                    <div className="flex flex-wrap items-center gap-2">
                      <Network className="size-4 text-primary" />
                      <span className="font-semibold">
                        {String(status.identity.name || "Phoenix")}
                      </span>
                      <Badge tone={status.enabled ? "green" : "gray"}>
                        {status.enabled ? "network enabled" : "network disabled"}
                      </Badge>
                      <span className="font-mono text-muted-foreground">
                        {String(status.identity.agent_id || "unknown id")}
                      </span>
                    </div>
                    <p className="text-muted-foreground">
                      Local persistence:{" "}
                      {optStr(fieldValue(status.persistence, "backend")) || "unknown"} · no broker
                      required.
                    </p>
                  </div>
                )}
              </StateBoundary>
            </div>
          </SettingsCard>

          {status && (
            <SettingsCard
              title="Discovery providers"
              description="Each provider's own state, exactly as the Gateway reported it."
            >
              <div className="flex flex-wrap gap-1 py-3">
                {Object.entries(status.discovery).map(([name, value]) => (
                  <Badge key={name} tone={discoveryTone(fieldValue(value, "running"))}>
                    {name}:{" "}
                    {fieldValue(value, "running") === true
                      ? "running"
                      : fieldValue(value, "available") === true
                        ? "available"
                        : "off"}
                  </Badge>
                ))}
              </div>
            </SettingsCard>
          )}

          {status && (
            <SettingsCard
              title="Pairing code"
              description="A friend redeems this code once, so share it only through a channel you trust."
            >
              <SettingsRow label="Current code" description="Hidden until you reveal it.">
                <div className="flex flex-col items-end gap-1">
                  {showPairingCode && status.pairing_code ? (
                    <div className="flex items-center gap-1">
                      <code className="min-w-0 max-w-48 truncate rounded bg-muted px-1.5 py-1 text-xs">
                        {status.pairing_code}
                      </code>
                      <button
                        type="button"
                        className="rounded p-1 hover:bg-muted"
                        onClick={() => void copyPairingCode()}
                        aria-label="Copy pairing code"
                      >
                        <Copy className="size-3.5" />
                      </button>
                    </div>
                  ) : (
                    <button
                      type="button"
                      className="text-xs text-primary hover:underline"
                      onClick={() => setShowPairingCode(true)}
                    >
                      Reveal pairing code
                    </button>
                  )}
                  <button
                    type="button"
                    className="text-xs text-muted-foreground hover:text-foreground hover:underline"
                    onClick={() => setConfirmRotate(true)}
                    disabled={busy}
                  >
                    Rotate code
                  </button>
                </div>
              </SettingsRow>
            </SettingsCard>
          )}
        </SectionTabPanel>

        {/* ── Connect ─────────────────────────────────────────────────── */}
        <SectionTabPanel label="Connect" active={tab === "connect"} className="space-y-4">
          <PeerConnectPanel status={status} onConnected={handleConnected} />
        </SectionTabPanel>

        {/* ── Peers ───────────────────────────────────────────────────── */}
        <SectionTabPanel label="Peers" active={tab === "peers"} className="space-y-4">
          <SettingsCard
            title="Discovered peers"
            description="Untrusted cards are visible; pair before sending."
          >
            <div className="space-y-3 py-3">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="relative min-w-48 flex-1">
                  <Search className="pointer-events-none absolute left-2.5 top-2.5 size-3.5 text-muted-foreground" />
                  <input
                    className={`${inputCls} pl-8`}
                    value={search}
                    onChange={(event) => setSearch(event.target.value)}
                    placeholder="Search id, name, skill…"
                    aria-label="Search peers"
                  />
                </div>
                <Badge tone="blue">{peers.length} total</Badge>
              </div>
              <StateBoundary
                loading={loading && peers.length === 0}
                empty={!loading && filteredPeers.length === 0}
                emptyState={
                  search.trim() !== "" && peers.length > 0 ? (
                    <EmptyState
                      title="No peers match this search"
                      hint={`The roster has ${peers.length} peer${peers.length === 1 ? "" : "s"}; none match "${search.trim()}". This filters the roster — it is not a report that no peers exist.`}
                      action={
                        <Btn variant="ghost" onClick={() => setSearch("")}>
                          Clear search
                        </Btn>
                      }
                    />
                  ) : (
                    <EmptyState
                      title="No peers reported"
                      hint="Run LAN discovery or pair a manually addressed peer. An empty result is not proof that the Internet is unreachable."
                    />
                  )
                }
                skeleton={<SkeletonList rows={3} />}
              >
                <div className="space-y-2">
                  {filteredPeers.map((peer) => (
                    <div
                      key={peer.agent_id}
                      className="rounded-xl border border-border/60 p-2.5 text-xs"
                    >
                      <div className="flex flex-wrap items-center gap-2">
                        <CircleDot className="size-3.5 text-primary" />
                        <span className="font-semibold">{peerLabel(peer)}</span>
                        <Badge tone={trustTone(peer.trust)}>{peer.trust}</Badge>
                        <span className="font-mono text-muted-foreground">{peer.agent_id}</span>
                      </div>
                      <p className="mt-1 text-muted-foreground">
                        {peer.description || "No description supplied."}
                      </p>
                      <p className="mt-1 text-muted-foreground">
                        Skills:{" "}
                        {peer.capabilities.length ? peer.capabilities.join(", ") : "none declared"}
                      </p>
                      <div className="mt-2 flex flex-wrap gap-1.5">
                        {peer.trust !== "blocked" && (
                          <Btn
                            variant="ghost"
                            disabled={busy}
                            onClick={() => void runTrust(peer, "blocked")}
                          >
                            <X className="size-3.5" /> Block
                          </Btn>
                        )}
                        {peer.trust === "blocked" && (
                          <Btn
                            variant="ghost"
                            disabled={busy}
                            onClick={() => void runTrust(peer, "discovered")}
                          >
                            <Check className="size-3.5" /> Allow discovery
                          </Btn>
                        )}
                      </div>
                    </div>
                  ))}
                </div>
              </StateBoundary>
            </div>
          </SettingsCard>

          <SettingsCard
            title="Pair a known endpoint"
            description="Use a direct Gateway URL, share the remote Phoenix pairing code out of band, then pair. The code is never placed in discovery or the Agent Card."
          >
            <div className="space-y-3 py-3">
              <Field
                label="Gateway endpoint"
                hint={`For example http://host:${endpoints.peer_hints}`}
              >
                <input
                  className={inputCls}
                  value={pairForm.endpoint}
                  onChange={(event) => setPairForm({ ...pairForm, endpoint: event.target.value })}
                  placeholder={`http://host:${endpoints.peer_hints}`}
                />
              </Field>
              <Field label="Remote pairing code">
                <input
                  className={inputCls}
                  type="password"
                  value={pairForm.pairing_code}
                  onChange={(event) =>
                    setPairForm({ ...pairForm, pairing_code: event.target.value })
                  }
                />
              </Field>
              <Field label="Expected agent id (optional)">
                <input
                  className={inputCls}
                  value={pairForm.expected_agent_id}
                  onChange={(event) =>
                    setPairForm({ ...pairForm, expected_agent_id: event.target.value })
                  }
                  placeholder="alpha-…"
                />
              </Field>
              <Btn
                disabled={busy || !pairForm.endpoint.trim() || !pairForm.pairing_code.trim()}
                onClick={() => void runPair()}
              >
                <ShieldCheck className="size-3.5" /> Pair peer
              </Btn>
            </div>
          </SettingsCard>
        </SectionTabPanel>

        {/* ── Sessions ────────────────────────────────────────────────── */}
        <SectionTabPanel label="Sessions" active={tab === "sessions"} className="space-y-4">
          <SettingsCard
            title="Create a communication topology"
            description="A conversation is a topology plus its participants."
          >
            <div className="space-y-3 py-3">
              <div className="grid gap-2 md:grid-cols-2">
                <Field label="Conversation name">
                  <input
                    className={inputCls}
                    value={conversationForm.title}
                    onChange={(event) =>
                      setConversationForm({ ...conversationForm, title: event.target.value })
                    }
                  />
                </Field>
                <Field label="Topology" hint="The Gateway validates participant counts.">
                  <select
                    className={inputCls}
                    value={conversationForm.mode}
                    onChange={(event) =>
                      setConversationForm({
                        ...conversationForm,
                        mode: event.target.value as PeerConversationMode,
                      })
                    }
                  >
                    {MODES.map((mode) => (
                      <option key={mode.value} value={mode.value}>
                        {mode.label} — {mode.hint}
                      </option>
                    ))}
                  </select>
                </Field>
              </div>
              <div>
                <div className="mb-1 text-xs font-semibold">Participants</div>
                {peers.length === 0 ? (
                  <p className="text-xs text-muted-foreground">Discover or pair peers first.</p>
                ) : (
                  <div className="flex flex-wrap gap-1.5">
                    {peers.map((peer) => {
                      const selected = conversationForm.participants.includes(peer.agent_id);
                      return (
                        <button
                          key={peer.agent_id}
                          type="button"
                          onClick={() => toggleParticipant(peer.agent_id)}
                          className={`rounded-lg border px-2 py-1 text-xs ${selected ? "border-primary bg-primary/10 text-primary" : "border-border text-muted-foreground hover:bg-muted"}`}
                        >
                          {peerLabel(peer)}
                        </button>
                      );
                    })}
                  </div>
                )}
                <p className="mt-2 text-xs text-muted-foreground">
                  This Phoenix installation is included automatically as the local participant.
                </p>
              </div>
              <Btn
                disabled={busy || conversationForm.participants.length === 0}
                onClick={() => void runCreateConversation()}
              >
                <Plus className="size-3.5" /> Create conversation
              </Btn>
            </div>
          </SettingsCard>

          <SettingsCard
            title="Peer sessions"
            description="Every conversation this installation knows about."
          >
            <div className="space-y-3 py-3">
              <div className="flex items-center justify-between gap-2">
                <span className="text-xs text-muted-foreground">
                  Select a session to read and answer it.
                </span>
                {status !== null && <Badge tone="blue">{conversations.length}</Badge>}
              </div>
              <StateBoundary
                loading={loading && conversations.length === 0}
                empty={!loading && conversations.length === 0}
                emptyState={
                  <EmptyState
                    title="No peer conversations"
                    hint="Create a direct, one-to-many, many-to-one, many-to-many, or broadcast session above."
                  />
                }
                skeleton={<SkeletonList rows={2} />}
              >
                <div className="grid gap-2 md:grid-cols-2">
                  {conversations.map((conversation) => (
                    <button
                      key={conversation.conversation_id}
                      type="button"
                      onClick={() => setSelectedConversationId(conversation.conversation_id)}
                      className={`rounded-xl border p-2.5 text-left text-xs ${selectedConversationId === conversation.conversation_id ? "border-primary bg-primary/5" : "border-border/60 hover:bg-muted"}`}
                    >
                      <div className="flex items-center gap-2">
                        <span className="font-semibold">{conversation.title}</span>
                        <Badge tone="blue">{conversation.mode}</Badge>
                      </div>
                      <p className="mt-1 text-muted-foreground">
                        {conversation.participants.length} participants · {conversation.status}
                      </p>
                    </button>
                  ))}
                </div>
              </StateBoundary>
            </div>
          </SettingsCard>

          {selectedConversation && (
            <SettingsCard title={selectedConversation.title}>
              <div className="py-3">
                <div className="flex items-center gap-2">
                  <MessageSquare className="size-4 text-primary" />
                  <Badge tone="blue">{selectedConversation.mode}</Badge>
                </div>
                <p className="mt-1 text-xs text-muted-foreground">
                  Participants: {selectedConversation.participants.join(", ")}
                </p>
                <div className="mt-3 max-h-80 space-y-2 overflow-y-auto">
                  {messages.length === 0 ? (
                    <EmptyState
                      title="No messages yet"
                      hint="Send a message to create the first server-confirmed delivery record."
                    />
                  ) : (
                    messages.map((message) => (
                      <button
                        key={message.message_id}
                        type="button"
                        onClick={() => void runRead(message)}
                        className="w-full rounded-xl border border-border/60 p-2 text-left text-xs hover:bg-muted"
                      >
                        <div className="flex flex-wrap items-center gap-2">
                          <span className="font-semibold">{message.sender_id}</span>
                          <Badge tone={message.direction === "inbound" ? "cyan" : "blue"}>
                            {message.direction}
                          </Badge>
                          <span className="text-muted-foreground">{message.status}</span>
                        </div>
                        <p className="mt-1 whitespace-pre-wrap break-words">
                          {message.text || "(structured payload)"}
                        </p>
                        {message.deliveries.length > 0 && (
                          <div className="mt-1 flex flex-wrap gap-1">
                            {message.deliveries.map((delivery) => (
                              <Badge
                                key={delivery.recipient_id}
                                tone={
                                  delivery.status === "delivered" || delivery.status === "read"
                                    ? "green"
                                    : delivery.status === "failed"
                                      ? "red"
                                      : "amber"
                                }
                              >
                                {delivery.recipient_id}: {delivery.status}
                              </Badge>
                            ))}
                          </div>
                        )}
                      </button>
                    ))
                  )}
                </div>
                <div className="mt-3 flex gap-2">
                  <input
                    className={inputCls}
                    value={messageText}
                    onChange={(event) => setMessageText(event.target.value)}
                    onKeyDown={(event) => {
                      if (event.key === "Enter" && !event.shiftKey) {
                        event.preventDefault();
                        void runSend();
                      }
                    }}
                    placeholder="Message this peer session…"
                  />
                  <Btn disabled={busy || !messageText.trim()} onClick={() => void runSend()}>
                    <Send className="size-3.5" /> Send
                  </Btn>
                </div>
              </div>
            </SettingsCard>
          )}
        </SectionTabPanel>

        <ConfirmDialog
          open={confirmPublish}
          onCancel={() => setConfirmPublish(false)}
          onConfirm={async () => {
            await runPublishGitHub();
            setConfirmPublish(false);
          }}
          title="Publish this Agent Card?"
          description="It goes to the configured GitHub rendezvous repository. Do not use a repository for pairing codes or messages."
          confirmLabel="Publish card"
        />

        <ConfirmDialog
          open={confirmRotate}
          onCancel={() => setConfirmRotate(false)}
          onConfirm={async () => {
            await runRotateCode();
            setConfirmRotate(false);
          }}
          title="Rotate the pairing code?"
          description="Existing peers must be paired again with the new code."
          confirmLabel="Rotate code"
          destructive
        />
      </div>
    </div>
  );
}

function RadioIcon() {
  return <Activity className="size-3.5" />;
}
