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
