import type React from "react";
import { Link as RouterLink } from "react-router-dom";

/**
 * Drop-in replacement for `next/link` used while the UI runs under Vite.
 * `next/link` takes `href`; React Router's `Link` takes `to`. This shim
 * keeps the call sites that used `next/link` unchanged.
 */
export type LinkProps = Omit<React.ComponentProps<typeof RouterLink>, "to"> & {
  href?: string | number | { pathname?: string; search?: string; hash?: string };
  to?: React.ComponentProps<typeof RouterLink>["to"];
};

export default function Link({ href, to, ...rest }: LinkProps) {
  return <RouterLink to={(to ?? href) as any} {...rest} />;
}