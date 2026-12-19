"use client";

/**
 * The lazy boundary around the markdown renderer.
 *
 * `MarkdownMessage` pulls in react-markdown + remark-gfm, so it is imported
 * dynamically: the chunk is fetched the first time a markdown body actually
 * renders, and the module cache resolves it exactly once for every later
 * render - a streaming reply keeps the same mounted renderer after that first
 * load instead of suspending on every token.
 *
 * While the chunk loads, the same text is shown as plain text rather than an
 * empty box: a long answer must never disappear behind the suspense.
 */

import { lazy, Suspense } from "react";

import type { MarkdownMessageProps } from "./MarkdownMessage";

const MarkdownMessage = lazy(() => import("./MarkdownMessage"));

export function LazyMarkdownMessage(props: MarkdownMessageProps) {
  return (
    <Suspense
      fallback={
        <div className="whitespace-pre-wrap break-words">{props.children}</div>
      }
    >
      <MarkdownMessage {...props} />
    </Suspense>
  );
}
