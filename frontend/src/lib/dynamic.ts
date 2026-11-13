import React from "react";

/**
 * Drop-in replacement for `next/dynamic`. In a Vite SPA every section is
 * client-rendered, so `React.lazy` + `Suspense` is the equivalent. The
 * 50+ call sites in ChatView stay unchanged.
 */
export default function dynamic(
  loader: () => Promise<{ default: React.ComponentType<any> }>,
  options?: { loading?: () => React.ReactNode },
) {
  const Lazy = React.lazy(loader);
  const fallback = options?.loading ? options.loading() : null;
  return function DynamicComponent(props: Record<string, unknown>) {
    return React.createElement(
      React.Suspense,
      { fallback },
      React.createElement(Lazy, props),
    );
  };
}