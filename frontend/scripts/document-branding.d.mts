/** Centralized branding metadata the Vite document is rendered with. */
export interface BrandingMetadata {
  name: string;
  description: string;
  [key: string]: unknown;
}
/** Apply the branding metadata to the Vite index document. */
export function documentBranding(html: string, branding: BrandingMetadata): string;
