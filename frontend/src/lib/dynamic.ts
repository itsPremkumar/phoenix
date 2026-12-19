import React from "react";

/**
 * The erased component boundary for heterogeneous registries.
 *
 * React's own `ElementType` is the documented "any component" type: every
 * function, class and memo component is assignable to it, while its props are
 * recovered with `ComponentProps` where a call site actually knows them.
 */
export type LooseComponent = React.ElementType;

/**
 * Drop-in replacement for `next/dynamic`. In a Vite SPA every section is
 * client-rendered, so `React.lazy` + `Suspense` is the equivalent. The
 * 50+ call sites in ChatView stay unchanged.
 *
 * Generic over the loaded component itself, so a call site gets back a
 * component with exactly the props it imported. The heterogeneous view
 * registry stores its loaders through {@link LooseComponent}, whose props
 * resolve to React's permissive default.
 */
export default function dynamic<T extends React.ElementType>(
  loader: () => Promise<{ default: T }>,
  options?: { loading?: () => React.ReactNode },
): React.ComponentType<React.ComponentProps<T>> {
  const fallback = options?.loading ? options.loading() : null;
  const Lazy = React.lazy(async () => {
    const module = await loader();
    const component = module.default;
    if (typeof component === "string") {
      throw new Error("dynamic() loaded an intrinsic element name, not a component.");
    }
    return { default: component as React.ComponentType<React.ComponentProps<T>> };
  });
  return (props: React.ComponentProps<T>) =>
    React.createElement(
      React.Suspense,
      { fallback },
      React.createElement(Lazy, props),
    );
}
