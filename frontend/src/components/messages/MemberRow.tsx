"use client";

// One member row in the details roster.

import { OPERATOR, type PresenceState } from "@/lib/comm";
import { Avatar } from "./Avatar";
import { resolveIdentity } from "./identity";

/** One member row in the roster: avatar, dot, name, optional role, and its state. */
export function MemberRow(props: {
  name: string;
  displayName?: string | null;
  role?: string | null;
  state: PresenceState | null;
  dotClass: string;
  /**
   * A short fact beside the name (presence label, "via parent", a rule…).
   * Empty means the read reported nothing to say, and the row renders no
   * trailing text rather than repeating "not reported" on every member.
   */
  detail?: string;
  title: string;
  muted?: boolean;
  /** Profile pictures, keyed by agent name; absent one renders initials. */
  avatars?: Record<string, string> | undefined;
}) {
  const mine = props.name === OPERATOR;
  // One identity for the mark, the name and the tint: the same answer the
  // inbox row and the room header render for this agent.
  const identity = resolveIdentity({
    name: props.name,
    displayName: props.displayName,
    avatar: props.avatars?.[props.name] ?? null,
  });
  return (
    <div
      className={`flex items-center gap-2.5 text-xs rounded-lg px-1.5 py-1.5 hover:bg-muted/40 transition-colors dur-fast ${props.muted ? "opacity-80" : ""}`}
      title={props.title}
    >
      <Avatar
        name={identity.key}
        avatar={identity.avatar}
        title={identity.handle}
        size="sm"
      >
        <span
          className={`absolute -right-0.5 -bottom-0.5 size-2.5 rounded-full ring-2 ring-background ${props.dotClass}`}
          aria-hidden="true"
        />
      </Avatar>
      <span className="min-w-0 flex-1">
        <span
          className="font-semibold truncate block"
          style={{ color: mine ? undefined : identity.accent }}
        >
          {mine ? "You (operator)" : identity.displayName}
        </span>
        {props.role && (
          <span className="text-xs text-muted-foreground truncate block">
            {props.role}
          </span>
        )}
      </span>
      {props.detail ? (
        <span className="text-xs text-muted-foreground shrink-0 text-right">
          {props.detail}
        </span>
      ) : null}
    </div>
  );
}
