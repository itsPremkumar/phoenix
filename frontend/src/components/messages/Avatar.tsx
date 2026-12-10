"use client";

// The one avatar mark the Messages surface renders.

import type * as React from "react";
import { Users } from "lucide-react";
import { senderColor } from "@/lib/comm";
import { initials } from "./shared";

/**
 * The one avatar mark this surface renders.
 *
 * The tint is `senderColor` — the same hash the sender names already use — so a
 * bot is the same colour in the list, the header and the roster. A room has no
 * sender name to hash, so it keeps one fixed tint and a people glyph: invented
 * initials like "PA" for `project-atlas` would read as an agent's name, which
 * is a claim about the roster that no read made.
 */
export function Avatar(props: {
  name: string;
  group?: boolean;
  avatar?: string | null;
  title?: string | undefined;
  size?: "sm" | "md" | "lg";
  className?: string;
  children?: React.ReactNode;
}) {
  const sizing = {
    sm: "size-6 text-xs",
    md: "size-8 text-xs",
    lg: "size-10 text-[12px]",
  }[props.size ?? "md"];
  const avatar = props.avatar ?? "";
  // A picture is either a real image URL or a glyph; the two are drawn on
  // different grounds. Painting an emoji on the saturated sender colour makes
  // it muddy, so a glyph sits on a neutral surface instead.
  const isImage =
    avatar.startsWith("http") ||
    avatar.startsWith("data:") ||
    avatar.startsWith("/");
  const background = isImage
    ? "transparent"
    : avatar
      ? "bg-muted"
      : props.group
        ? "#5566ff"
        : senderColor(props.name);
  return (
    <span className={`relative inline-flex shrink-0 ${props.className ?? ""}`}>
      <span
        className={`${sizing} rounded-full inline-flex items-center justify-center font-bold ring-1 ring-agent-line-subtle ${isImage ? "overflow-hidden" : ""} ${background.startsWith("bg-") ? background : background.startsWith("#") ? "text-primary-foreground" : ""}`}
        style={
          background.startsWith("bg-") ? undefined : { backgroundColor: background }
        }
        title={props.title}
        aria-hidden="true"
      >
        {avatar ? (
          isImage ? (
            <img
              src={avatar}
              alt=""
              className="h-full w-full object-cover rounded-full"
            />
          ) : (
            <span className="leading-none">{avatar}</span>
          )
        ) : props.group ? (
          <Users className="size-4" />
        ) : (
          initials(props.name)
        )}
      </span>
      {props.children}
    </span>
  );
}
