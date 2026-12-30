/** Keep Vite's real HTML metadata on the same branding contract as the UI. */
function escapeHtml(value) {
  return value
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;")
    .replaceAll("'", "&#39;");
}

/** @param {string} html @param {{ name: string, description: string }} branding */
export function documentBranding(html, branding) {
  if (
    typeof html !== "string" ||
    typeof branding?.name !== "string" ||
    !branding.name.trim() ||
    typeof branding.description !== "string" ||
    !branding.description.trim()
  ) {
    throw new Error("The Vite document requires centralized, non-empty branding metadata");
  }
  if (!/<title\b[^>]*>[\s\S]*?<\/title\s*>/i.test(html) || !/<\/head\s*>/i.test(html)) {
    throw new Error("The Vite document must contain a title and head");
  }
  return html
    .replace(
      /<title\b[^>]*>[\s\S]*?<\/title\s*>/gi,
      () => `<title>${escapeHtml(branding.name)}</title>`,
    )
    .replace(/<meta\b(?=[^>]*\bname\s*=\s*["']description["'])[^>]*>/gi, "")
    .replace(
      /<\/head\s*>/i,
      () => `<meta name="description" content="${escapeHtml(branding.description)}" />\n  </head>`,
    );
}
