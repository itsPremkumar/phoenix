import React from "react";

/**
 * Drop-in replacement for `next/dynamic`. In a Vite SPA every section is
 * client-rendered, so `React.lazy` + `Suspense` is the equivalent. The
 * 50+ call sites in ChatView stay unchanged.
 *
 * The generic overload keeps the loaded component's own prop types (a bare
 * `Record<string, unknown>` erased them); the second overload accepts the
 * heterogeneous loader union the view registry stores.
 */
export default function dynamic<T extends React.ComponentType<any>>(
  loader: () => Promise<{ default: T }>,
  options?: { loading?: () => React.ReactNode },
): T;
export default function dynamic(
  loader: () => Promise<{ default: React.ComponentType<any> }>,
  options?: { loading?: () => React.ReactNode },
): React.ComponentType<any>;
export default function dynamic(
  loader: () => Promise<{ default: React.ComponentType<any> }>,
  options?: { loading?: () => React.ReactNode },
): React.ComponentType<any> {
  const Lazy = React.lazy(loader);
  const fallback = options?.loading ? options.loading() : null;
  function DynamicComponent(props: Record<string, unknown>) {
    return React.createElement(
      React.Suspense,
      { fallback },
      React.createElement(Lazy, props),
    );
  }
  return DynamicComponent;
}
