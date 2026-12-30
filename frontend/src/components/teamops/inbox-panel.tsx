"use client";

import { Plus, RefreshCw, Send } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { useInitialLoad } from "@/components/hooks/use-initial-load";
import { StateBoundary } from "@/components/patterns";
import { type ReadState, rowStamp } from "@/components/teamops/shared";
import { Btn, EmptyState, inputCls } from "@/components/ui";
import { errMsg } from "@/lib/http";
import {
  fetchInbox,
  fetchRoster,
  type InboxMessage,
  type RosterAgent,
  registerRosterAgent,
  sendAgentMessage,
} from "@/lib/inbox";

/**
 * The count a read can honestly display.
 *
 * A list seeded to `[]` renders "(0)" while the request is in flight and again
 * after it failed - a measured-empty claim the server never made. Only a ready
 * read has a number: a read in flight is "…", a failed one is "?".
 */
function readCount(state: ReadState<unknown[]>): string {
  if (state.status === "ready") return String(state.value.length);
  return state.status === "loading" ? "…" : "?";
}

export function InboxPanel(props: { threadId: string | null; onError: (m: string) => void }) {
  const { threadId, onError } = props;
  // Both lists are reads, not facts: an array seeded to [] rendered "(0)" and
  // "Nobody registered yet" / "No messages" while loading and after a failure
  // - a measured-empty claim the server never made.
  const [roster, setRoster] = useState<ReadState<RosterAgent[]>>({ status: "loading" });
  const [who, setWho] = useState("");
  const [msgs, setMsgs] = useState<ReadState<InboxMessage[]>>({ status: "loading" });
  const [showRegister, setShowRegister] = useState(false);
  const [regName, setRegName] = useState("");
  const [sendTo, setSendTo] = useState("");
  const [sendText, setSendText] = useState("");

  const loadRoster = useCallback(async () => {
    if (!threadId) return;
    setRoster({ status: "loading" });
    try {
      const r = await fetchRoster(threadId);
      setRoster({ status: "ready", value: r });
      const first = r[0];
      // Functional update: reading `who` here would put it in the callback's
      // dependencies, so the reset effect would re-run on every selection.
      if (first) setWho((current) => current || first.name);
    } catch (e) {
      setRoster({ status: "error", reason: errMsg(e) });
      onError(errMsg(e));
    }
  }, [threadId, onError]);

  const loadInbox = async (agent: string) => {
    if (!props.threadId || !agent) return;
    setMsgs({ status: "loading" });
    try {
      setMsgs({ status: "ready", value: await fetchInbox(props.threadId, agent) });
    } catch (e) {
      setMsgs({ status: "error", reason: errMsg(e) });
      props.onError(errMsg(e));
    }
  };

  // A different roster read (thread changed) invalidates the inbox view state;
  // adjusting it during render keeps it out of the read effect.
  const [loadedRosterBy, setLoadedRosterBy] = useState(() => loadRoster);
  if (loadRoster !== loadedRosterBy) {
    setLoadedRosterBy(loadRoster);
    setRoster({ status: "loading" });
    setMsgs({ status: "loading" });
    setWho("");
  }

  useInitialLoad(loadRoster);

  useEffect(() => {
    if (!who || !threadId) return;
    let live = true;
    void (async () => {
      setMsgs({ status: "loading" });
      try {
        const result = await fetchInbox(threadId, who);
        if (live) setMsgs({ status: "ready", value: result });
      } catch (e) {
        if (live) {
          setMsgs({ status: "error", reason: errMsg(e) });
          onError(errMsg(e));
        }
      }
    })();
    return () => {
      live = false;
    };
  }, [who, threadId, onError]);

  if (!props.threadId) {
    return (
      <EmptyState title="Pick a chat first" hint="The agent inbox lives inside a conversation." />
    );
  }

  // The roster is a read: only a ready one has names to offer.
  const agents = roster.status === "ready" ? roster.value : [];
  const registerAgent = () => {
    const name = regName.trim();
    if (!name || !threadId) return;
    void registerRosterAgent(threadId, name)
      .then(() => {
        setRegName("");
        setShowRegister(false);
        void loadRoster();
      })
      .catch((error) => onError(errMsg(error)));
  };
  const sendMessage = () => {
    const content = sendText.trim();
    if (!content || !threadId) return;
    void sendAgentMessage(threadId, who, sendTo || "all", content)
      .then(() => {
        setSendText("");
        void loadInbox(who);
      })
      .catch((error) => onError(errMsg(error)));
  };

  return (
    <div className="space-y-2">
      <div className="rounded-2xl border border-border/60 bg-card p-4">
        <div className="flex items-center gap-2 mb-2">
          <p className="text-xs font-semibold flex-1">Who's in this chat ({readCount(roster)})</p>
          <Btn variant="ghost" onClick={() => void loadRoster()}>
            <RefreshCw className="size-3.5" /> Refresh
          </Btn>
          <Btn variant="ghost" onClick={() => setShowRegister((v) => !v)}>
            <Plus className="size-3.5" /> Add agent
          </Btn>
        </div>
        {showRegister && (
          <div className="flex gap-2 mb-2">
            <input
              value={regName}
              onChange={(e) => setRegName(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") registerAgent();
              }}
              placeholder="Agent name, e.g. researcher…"
              className={inputCls}
              aria-label="Agent name"
            />
            <Btn onClick={registerAgent}>Add</Btn>
          </div>
        )}
        <StateBoundary
          loading={roster.status === "loading"}
          error={
            roster.status === "error" ? `The bot roster could not be read: ${roster.reason}` : null
          }
          onRetry={() => void loadRoster()}
          empty={roster.status === "ready" && roster.value.length === 0}
          emptyState={
            <p className="text-xs text-muted-foreground">
              Nobody registered yet — add the agents working here.
            </p>
          }
        >
          <div className="flex gap-1.5 flex-wrap">
            {agents.map((a) => (
              <button
                key={a.name}
                type="button"
                onClick={() => setWho(a.name)}
                className={`text-xs px-2.5 py-1.5 rounded-lg border font-medium ${who === a.name ? "border-primary bg-primary/10 text-primary" : "border-border/70 text-muted-foreground hover:text-foreground"}`}
              >
                {a.name} — {a.status}
              </button>
            ))}
          </div>
        </StateBoundary>
      </div>

      {who && (
        <div className="rounded-2xl border border-border/60 bg-card p-4 space-y-2">
          <p className="text-xs font-semibold">
            Inbox: {who} ({readCount(msgs)})
          </p>
          <div className="space-y-1.5 max-h-56 overflow-y-auto">
            <StateBoundary
              loading={msgs.status === "loading"}
              error={msgs.status === "error" ? `The inbox could not be read: ${msgs.reason}` : null}
              onRetry={() => void loadInbox(who)}
              empty={msgs.status === "ready" && msgs.value.length === 0}
              emptyState={
                <p className="text-xs text-muted-foreground">No messages — write one below.</p>
              }
            >
              {msgs.status === "ready" &&
                msgs.value.slice(-20).map((m) => (
                  <div key={m.id} className="text-xs rounded-lg bg-muted/40 px-2.5 py-1.5">
                    <span className="font-semibold">
                      {m.from || "?"} → {m.to || "all"}:{" "}
                    </span>
                    {m.content.slice(0, 500)}
                    {rowStamp(m.createdAt)}
                  </div>
                ))}
            </StateBoundary>
          </div>
          <div className="flex flex-col sm:flex-row gap-2">
            <select
              value={sendTo}
              onChange={(e) => setSendTo(e.target.value)}
              className={`${inputCls} sm:max-w-40`}
              aria-label="Send to"
            >
              <option value="">Everyone</option>
              {agents
                .filter((a) => a.name !== who)
                .map((a) => (
                  <option key={a.name} value={a.name}>
                    {a.name}
                  </option>
                ))}
            </select>
            <input
              value={sendText}
              onChange={(e) => setSendText(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") sendMessage();
              }}
              placeholder={`Message as ${who}…`}
              className={inputCls}
              aria-label="Agent message"
            />
            <Btn onClick={sendMessage}>
              <Send className="size-3.5" /> Send
            </Btn>
          </div>
        </div>
      )}
    </div>
  );
}
