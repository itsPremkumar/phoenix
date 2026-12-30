import { Megaphone, MessageSquareText, Plus } from "lucide-react";
import { type ReactElement, useState } from "react";

import Link from "@/components/Link";
import { Field, inputCls } from "@/components/ui";
import type { Overview } from "@/lib/company";
import * as api from "@/lib/company";
import { botDetailUrl } from "@/lib/workspace-view";

import { reasonOf } from "./company-reasons";
import { ActionButton, Chip, CompanyCard, CompanyReadState, StateDot } from "./company-state";
import { CompanyTabPanel, CompanyTabs } from "./company-tabs";

/** The company's group rooms, with create, open and announce kept together. */
function GroupRooms({
  data,
  onReload,
  onOpenRoom,
}: {
  data: Overview;
  onReload: () => Promise<void>;
  onOpenRoom?: ((roomName: string) => void) | undefined;
}): ReactElement {
  const [name, setName] = useState("");
  const [topic, setTopic] = useState("");
  const [message, setMessage] = useState("");
  const [err, setErr] = useState<string | null>(null);
  const [sent, setSent] = useState<string | null>(null);

  return (
    <CompanyCard
      title="Group rooms"
      hint="Real group rooms shared with the Messages view. The company posts announcements; liveness stays a silent pulse so nobody trains themselves to ignore the channel."
    >
      <div className="grid gap-2 sm:grid-cols-[1fr_1fr_auto] sm:items-end">
        <Field label="Room name">
          <input
            value={name}
            onChange={(event) => setName(event.target.value)}
            placeholder="engineering"
            className={inputCls}
          />
        </Field>
        <Field label="Topic">
          <input
            value={topic}
            onChange={(event) => setTopic(event.target.value)}
            placeholder="What this room is for"
            className={inputCls}
          />
        </Field>
        <ActionButton
          tone="primary"
          disabled={!name}
          onClick={() => {
            setErr(null);
            void api
              .createGroup(data.company.company_id, { name, topic })
              .then(async () => {
                setName("");
                setTopic("");
                await onReload();
              })
              .catch((failure: unknown) => setErr(reasonOf(failure)));
          }}
        >
          <Plus aria-hidden="true" className="size-3.5" /> Create
        </ActionButton>
      </div>

      {err ? (
        <CompanyReadState
          what="the room action"
          errorTitle="The room action was refused."
          error={err}
        />
      ) : null}
      {sent ? <p className="text-xs text-agent-status-online">{sent}</p> : null}

      {data.company.groups.length === 0 ? (
        <p className="rounded-xl border border-dashed border-agent-line-subtle px-4 py-6 text-center text-xs text-agent-ink-tertiary">
          No rooms yet. Create one above; it appears in the Messages view too.
        </p>
      ) : (
        <ul className="space-y-1.5">
          {data.company.groups.map((group) => (
            <li key={group.room_id} className="rounded-xl border border-agent-line-subtle p-3">
              <div className="flex flex-wrap items-center gap-2">
                <span className="text-xs font-semibold text-agent-ink-primary">
                  {group.name || group.room_id}
                </span>
                <Chip>{group.room_id}</Chip>
                {group.member_agent_handles.length > 0 ? (
                  <span className="text-xs text-agent-ink-tertiary">
                    {group.member_agent_handles.length} member(s)
                  </span>
                ) : null}
                {onOpenRoom ? (
                  <ActionButton
                    className="ml-auto"
                    disabled={!group.name}
                    title={`Open ${group.name || group.room_id} in Messages`}
                    onClick={() => onOpenRoom(group.name)}
                  >
                    <MessageSquareText aria-hidden="true" className="size-3.5" /> Open in Messages
                  </ActionButton>
                ) : null}
              </div>
              <div className="mt-2 flex gap-1.5">
                <input
                  value={message}
                  onChange={(event) => setMessage(event.target.value)}
                  placeholder="Announce something…"
                  aria-label={`Announcement to ${group.name || group.room_id}`}
                  className={inputCls}
                />
                <ActionButton
                  ariaLabel="Announce to the room"
                  disabled={!message}
                  onClick={() => {
                    setErr(null);
                    setSent(null);
                    void api
                      .announce(data.company.company_id, {
                        room_id: group.room_id,
                        content: message,
                      })
                      .then(() => {
                        setSent(`Posted to ${group.name || group.room_id}.`);
                        setMessage("");
                      })
                      .catch((failure: unknown) => setErr(reasonOf(failure)));
                  }}
                >
                  <Megaphone aria-hidden="true" className="size-3.5" />
                </ActionButton>
              </div>
            </li>
          ))}
        </ul>
      )}
    </CompanyCard>
  );
}

/**
 * The Messages tab.
 *
 * Group rooms stay first-class; the direct-message shortcuts are honest about
 * what the core client knows: an employee's canonical bot page, the shared
 * Bots workspace, and the Messages view. No direct room name is composed here,
 * because a guessed `direct-{handle}` is not the room the server created.
 */
export function CompanyMessagesPanel({
  data,
  onReload,
  onOpenRoom,
  onOpenEmployeeBot,
  onOpenMessages,
}: {
  data: Overview;
  onReload: () => Promise<void>;
  onOpenRoom?: ((roomName: string) => void) | undefined;
  onOpenEmployeeBot?: ((handle: string) => void) | undefined;
  onOpenMessages?: (() => void) | undefined;
}): ReactElement {
  const active = data.company.employments.filter((employment) => employment.status === "active");
  const [view, setView] = useState<"rooms" | "direct">("rooms");
  return (
    <div className="space-y-3">
      <CompanyTabs
        label="Message views"
        tabs={[
          { id: "rooms", label: "Group rooms", count: data.company.groups.length },
          { id: "direct", label: "Direct messages", count: active.length },
        ]}
        value={view}
        onChange={(id) => setView(id === "direct" ? "direct" : "rooms")}
      />
      <CompanyTabPanel label="Group rooms" active={view === "rooms"}>
        <GroupRooms data={data} onReload={onReload} {...(onOpenRoom ? { onOpenRoom } : {})} />
      </CompanyTabPanel>
      <CompanyTabPanel label="Direct messages" active={view === "direct"}>
        <CompanyCard
          title="Direct messages"
          hint="Direct rooms live in the Messages view; these are the people you can reach from here."
        >
          {active.length === 0 ? (
            <p className="text-xs text-agent-ink-tertiary">
              No active employees, so there is nobody to message directly yet.
            </p>
          ) : (
            <ul className="space-y-1.5">
              {active.map((employment) => (
                <li
                  key={employment.employment_id || employment.agent_handle}
                  className="flex flex-wrap items-center gap-2 rounded-xl border border-agent-line-subtle p-2.5"
                >
                  <StateDot state={employment.status} />
                  <Link
                    href={botDetailUrl(employment.agent_handle)}
                    className="text-xs font-semibold text-agent-accent-1 hover:underline"
                  >
                    {employment.agent_handle}
                  </Link>
                  <span className="text-xs text-agent-ink-tertiary">
                    {employment.employment_type}
                  </span>
                  {onOpenEmployeeBot ? (
                    <ActionButton
                      className="ml-auto"
                      onClick={() => onOpenEmployeeBot(employment.agent_handle)}
                    >
                      Open bot
                    </ActionButton>
                  ) : null}
                </li>
              ))}
            </ul>
          )}
          {onOpenMessages ? (
            <ActionButton onClick={onOpenMessages}>Open Messages</ActionButton>
          ) : (
            <p className="text-xs text-agent-ink-tertiary">
              The Messages view is not reachable from this surface right now.
            </p>
          )}
        </CompanyCard>
      </CompanyTabPanel>
    </div>
  );
}
