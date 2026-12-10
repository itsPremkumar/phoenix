"use client";

// One member row in the details roster.

import { OPERATOR, senderColor, type PresenceState } from "@/lib/comm";
import { Avatar } from "./Avatar";

/** One member row in the roster: avatar, dot, name, optional role, and its state. */
export function MemberRow(props: {
  name: string;
  displayName?: string | null;
  role?: string | null;
  state: PresenceState | null;
  dotClass: string;
  detail: string;
  title: string;
  muted?: boolean;
  /** Profile pictures, keyed by agent name; absent one renders initials. */
  avatars?: Record<string, string> | undefined;
}) {
  const mine = props.name === OPERATOR;
  return (
    <div
      className={`flex items-center gap-2.5 text-xs rounded-lg px-1.5 py-1.5 hover:bg-muted/40 transition-colors dur-fast ${props.muted ? "opacity-80" : ""}`}
      title={props.title}
    >
      <Avatar
        name={props.name}
        avatar={props.avatars?.[props.name] ?? null}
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
          style={{ color: mine ? undefined : senderColor(props.name) }}
        >
          {mine ? "You (operator)" : props.displayName || props.name}
        </span>
        {props.role && (
          <span className="text-xs text-muted-foreground truncate block">
            {props.role}
          </span>
        )}
      </span>
      <span className="text-xs text-muted-foreground shrink-0 text-right">
        {props.detail}
      </span>
    </div>
  );
}
