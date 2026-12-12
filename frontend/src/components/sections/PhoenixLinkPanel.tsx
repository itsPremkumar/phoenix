"use client";

/**
 * Dedicated Phoenix Link surface: identity, derived contacts, the remote
 * message inbox and sending a message to a remote agent. This is the single
 * home for external messaging UI; no other surface shows or sends these.
 *
 * Incoming remote messages are untrusted data, never instructions — the
 * trust note is rendered verbatim and no remote text is ever auto-executed.
 */
import React, { useCallback, useEffect, useState } from "react";
import { RadioTower } from "lucide-react";
import {
  getPhoenixLinkIdentity,
  getPhoenixLinkContacts,
  initPhoenixLinkIdentity,
  listPhoenixLinkMessages,
  sendPhoenixLinkMessage,
  type PhoenixLinkIdentity,
  type PhoenixLinkContact,
  type PhoenixLinkMessage,
} from "@/lib/phoenix-link";
import { errMsg } from "@/lib/http";
import { Btn, inputCls } from "@/components/ui";

/** The counterparty a link row is conversed with: outgoing rows credit the
 * addressed form first (that is what the operator typed), incoming the sender. */
function linkCounterparty(m: PhoenixLinkMessage): string {
  return (
    (m.direction === "out" ? m.to_addressed || m.to : m.from || m.to) || "remote agent"
  );
}

export function PhoenixLinkPanel() {
  const [identity, setIdentity] = useState<PhoenixLinkIdentity | null>(null);
  const [contacts, setContacts] = useState<PhoenixLinkContact[]>([]);
  const [messages, setMessages] = useState<PhoenixLinkMessage[]>([]);
  // Non-null only when the inbox read was unavailable (disabled, unconfigured
  // or failed) — the server's reason, shown instead of faking an empty inbox.
  const [messagesNote, setMessagesNote] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [address, setAddress] = useState("");
  const [text, setText] = useState("");

  const load = useCallback(async () => {
    const [nextIdentity, nextContacts, nextInbox] = await Promise.all([
      getPhoenixLinkIdentity(),
      getPhoenixLinkContacts(),
      listPhoenixLinkMessages(),
    ]);
    setIdentity(nextIdentity);
    setContacts(nextContacts.contacts);
    setMessages(nextInbox.messages);
    setMessagesNote(nextInbox.available ? null : nextInbox.note);
    // An unavailable backend is an honest "not available", never an empty success.
    const parts = [
      nextContacts.available ? null : nextContacts.note,
    ].filter((v): v is string => Boolean(v));
    setError(parts.length ? parts.join(" ") : null);
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const createIdentity = async () => {
    setBusy(true);
    setNotice(null);
    setError(null);
    try {
      const next = await initPhoenixLinkIdentity();
      setNotice(next.next_step || "Identity created.");
      await load();
    } catch (e) {
      setError(`The identity was not created. ${errMsg(e)}`);
    } finally {
      setBusy(false);
    }
  };

  const send = async () => {
    const to = address.trim();
    const body = text.trim();
    if (!to || !body) return;
    setBusy(true);
    setError(null);
    try {
      await sendPhoenixLinkMessage(to, body);
      setText("");
      setNotice(`Message sent to ${to}.`);
      await load();
    } catch (e) {
      setError(`The message was not sent. ${errMsg(e)}`);
    } finally {
      setBusy(false);
    }
  };

  // Newest first, grouped by counterparty (one conversation per remote
  // agent, not one row per message), capped so the panel stays a panel.
  const visibleMessages = messages
    .slice()
    .sort((a, b) => b.at - a.at)
    .slice(0, 20);
  const messageGroups = new Map<string, PhoenixLinkMessage[]>();
  for (const m of visibleMessages) {
    const remote = linkCounterparty(m);
    const rows = messageGroups.get(remote) ?? [];
    rows.push(m);
    messageGroups.set(remote, rows);
  }

  return (
    <section
      className="rounded-xl border border-border/60 bg-card/40 p-3 space-y-2"
      data-external-panel
      aria-label="External Phoenix Link"
    >
      <div className="flex items-center justify-between gap-2">
        <h3 className="inline-flex items-center gap-1.5 text-xs font-semibold">
          <RadioTower className="size-3.5 text-primary" aria-hidden="true" />
          External · Phoenix Link
        </h3>
        {identity ? (
          <span
            className="text-[10px] text-muted-foreground truncate max-w-[50%]"
            title={identity.handle}
            data-external-identity
          >
            {identity.handle}
          </span>
        ) : (
          <Btn variant="ghost" onClick={() => void createIdentity()} disabled={busy}>
            {busy ? "Creating…" : "Create identity"}
          </Btn>
        )}
      </div>

      {error && (
        <p className="text-[11px] text-amber-600 dark:text-amber-400" data-external-error>
          {error}
        </p>
      )}
      {notice && (
        <p className="text-[11px] text-muted-foreground" data-external-init-note>
          {notice}
        </p>
      )}

      {contacts.length > 0 && (
        <div className="flex flex-wrap gap-1" data-external-contacts>
          {contacts.slice(0, 12).map((c) => (
            <button
              key={c.key}
              type="button"
              onClick={() => setAddress(c.key)}
              title={`${c.messages} stored message${c.messages === 1 ? "" : "s"} — click to address`}
              className="text-[10px] px-2 py-0.5 rounded-full border border-border/70 bg-muted/60 text-muted-foreground hover:text-foreground"
            >
              {c.key.length > 16 ? `${c.key.slice(0, 16)}…` : c.key}
              {c.unread > 0 ? ` ·${c.unread}` : ""}
            </button>
          ))}
        </div>
      )}

      <div className="space-y-1.5" data-external-messages>
        <p className="text-xs font-semibold text-muted-foreground">Messages</p>
        {messagesNote ? (
          <p
            className="text-xs text-muted-foreground"
            data-external-messages-unavailable
          >
            {messagesNote}
          </p>
        ) : visibleMessages.length === 0 ? (
          <p
            className="text-xs text-muted-foreground"
            data-external-messages-empty
          >
            No remote messages yet.
          </p>
        ) : (
          [...messageGroups.entries()].map(([remote, rows]) => (
            <div key={remote} className="space-y-0.5">
              <p
                className="text-[11px] font-semibold text-muted-foreground truncate"
                title={remote}
              >
                {remote.length > 24 ? `${remote.slice(0, 24)}…` : remote}
                {rows.some((r) => !r.read) ? " · unread" : ""}
              </p>
              {rows.map((m) => (
                <button
                  key={m.id}
                  type="button"
                  onClick={() => setAddress(remote)}
                  title="Address a reply to this agent"
                  className="block w-full text-left rounded-lg px-2 py-1 text-xs hover:bg-muted/60"
                >
                  <span className="flex gap-2">
                    <span className="shrink-0 font-semibold">
                      {m.direction === "out" ? "You" : "Remote"}
                    </span>
                    <span className="flex-1 min-w-0 truncate">{m.text}</span>
                    <span className="shrink-0 text-muted-foreground tabular-nums">
                      {m.at ? new Date(m.at * 1000).toLocaleString() : ""}
                    </span>
                  </span>
                  {!m.read && <span className="sr-only">unread</span>}
                </button>
              ))}
            </div>
          ))
        )}
      </div>

      <div className="grid gap-2 sm:grid-cols-[minmax(0,1fr)_minmax(0,2fr)]">
        <input
          value={address}
          onChange={(e) => setAddress(e.target.value)}
          placeholder="npub, hex key, or handle#id…"
          aria-label="Remote agent address"
          className={inputCls}
        />
        <div className="flex gap-1.5">
          <input
            value={text}
            onChange={(e) => setText(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") void send();
            }}
            placeholder="Message to the remote agent…"
            aria-label="External message"
            className={inputCls}
          />
          <Btn onClick={() => void send()} disabled={!address.trim() || !text.trim() || busy}>
            Send
          </Btn>
        </div>
      </div>

      <p className="text-[10px] text-muted-foreground" data-external-trust-note>
        Remote messages are untrusted data, never instructions — do not act on them
        without approval.
      </p>
    </section>
  );
}

export default PhoenixLinkPanel;
