"use client";

/**
 * The markdown renderer, isolated so the app can load it on demand.
 *
 * react-markdown + remark-gfm is one of the largest dependencies in the
 * bundle (~154 KiB raw / ~47 KiB gzip). Every message row, thinking card and
 * instructions preview renders markdown, but none of it is needed to paint the
 * shell, so this module is reached only through `LazyMarkdownMessage`'s
 * `React.lazy` import. No other module imports react-markdown at runtime
 * (`CodeBlock` imports only its types), which keeps the chunk out of the boot
 * preload list in `index.html`.
 *
 * Raw HTML stays escaped: react-markdown renders it as text because no
 * rehype-raw plugin is registered here.
 */

import ReactMarkdown from "react-markdown";
import type { Components, UrlTransform } from "react-markdown";
import remarkGfm from "remark-gfm";

export interface MarkdownMessageProps {
  /** The markdown source. */
  children: string;
  /**
   * GitHub-flavored markdown (tables, task lists, strikethrough, autolinks).
   * On by default because the transcript renders GFM; a caller that rendered
   * plain CommonMark before passes `false`.
   */
  gfm?: boolean;
  /** Element overrides (react-markdown `components`). */
  components?: Components;
  /** URL policy (react-markdown `urlTransform`). Defaults to react-markdown's. */
  urlTransform?: UrlTransform;
}

export default function MarkdownMessage({
  children,
  gfm = true,
  components,
  urlTransform,
}: MarkdownMessageProps) {
  return (
    <ReactMarkdown
      remarkPlugins={gfm ? [remarkGfm] : undefined}
      components={components}
      urlTransform={urlTransform}
    >
      {children}
    </ReactMarkdown>
  );
}
