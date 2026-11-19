/**
 * A cross-feature link that always uses the canonical entity URL.
 * No feature writes `?view=...` by hand any more.
 */
"use client"

import Link from "@/components/Link"
import type { MouseEvent, ReactNode } from "react"
import { entityUrl, type EntityRef } from "@/lib/feature-navigation"

export function EntityLink({
  entity,
  children,
  className,
  title,
  onClickCapture,
}: {
  entity: EntityRef
  children: ReactNode
  className?: string
  title?: string
  onClickCapture?: (event: MouseEvent<HTMLAnchorElement>) => void
}) {
  return (
    <Link href={entityUrl(entity)} className={className} title={title} onClickCapture={onClickCapture}>
      {children}
    </Link>
  )
}

/** The shared "Open in…" link row used by detail panels across features. */
export function OpenInRow({
  links,
  label = "Open in",
}: {
  links: EntityRef[]
  label?: string
}) {
  if (links.length === 0) return null
  return (
    <div className="flex flex-wrap items-center gap-1.5 text-[11px]">
      <span className="text-muted-foreground">{label}:</span>
      {links.map((entity) => (
        <EntityLink
          key={`${entity.kind}:${entity.id}`}
          entity={entity}
          className="rounded-md border border-border/60 px-1.5 py-0.5 hover:bg-muted/60"
        >
          {entity.kind}
        </EntityLink>
      ))}
    </div>
  )
}
