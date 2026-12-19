"use client";


import phoenixLogo from "@/assets/images/phoenix.png";
import phoenixLogoAvif from "@/assets/images/phoenix.avif";
import { branding } from "@/lib/branding";

/**
 * The product mark's image: AVIF when the browser takes it, the PNG otherwise.
 *
 * The AVIF is 9 KB against the PNG's 150 KB - the same square raster, and this
 * mark renders on the landing hero of every visit, so the difference is paid on
 * the most-viewed screen in the app. `<picture>` (not a JS check) lets the
 * browser pick before downloading anything.
 */
function LogoImage(props: {
  size: number;
  className: string;
}) {
  return (
    <picture>
      <source srcSet={phoenixLogoAvif} type="image/avif" />
      <img
        src={phoenixLogo}
        alt={branding.logoAlt}
        width={props.size}
        height={props.size}
        decoding="async"
        className={props.className}
        style={{ width: props.size, height: props.size }}
      />
    </picture>
  );
}

/**
 * The product mark: the lion logo rendered together with the Phoenix wordmark
 * as a single branding element.
 *
 * Used in the app's most prominent surfaces — the sidebar header and the chat
 * landing hero — so the branding is visible on the main screens rather than
 * only on a splash or settings page.
 *
 * The logo is a square raster, so width and height are always equal and the
 * image scales with the surrounding text instead of stretching.
 */
export function BrandLogo({
  logoSize = 28,
  textClassName = "text-sm",
  className = "",
}: {
  /** Rendered size of the logo in pixels (square). */
  logoSize?: number;
  /** Classes for the wordmark text, so it can match its surface. */
  textClassName?: string;
  /** Classes for the wrapping element. */
  className?: string;
}) {
  return (
    <span className={`inline-flex items-center gap-2 ${className}`}>
      <LogoImage size={logoSize} className="shrink-0 rounded-lg object-contain" />
      <span className={`font-semibold tracking-tight ${textClassName}`}>{branding.wordmark}</span>
    </span>
  );
}

/** Logo-only mark for tight spaces (e.g. the collapsed sidebar). */
export function BrandMark({
  size = 24,
  className = "",
}: {
  size?: number;
  className?: string;
}) {
  return (
    <LogoImage
      size={size}
      className={`shrink-0 rounded-lg object-contain ${className}`}
    />
  );
}
