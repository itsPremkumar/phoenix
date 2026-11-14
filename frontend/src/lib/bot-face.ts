// bot-face.ts — the deterministic bot face (B3, Avatar system v2).
//
// Every bot gets a recognizable geometric face derived from its name — the
// same FNV hashing discipline as group-avatar.ts, so the face is:
//
//   * Deterministic — the same name (and lock seed) always yields the same
//     face, which is what makes a roster recognizable at a glance.
//   * Generated, never claimed — it is a data-URL SVG built locally, so it
//     costs no network and is never mistaken for an uploaded portrait. A real
//     uploaded/`avatar_url` picture always wins wherever one exists.
//   * State-aware — the caller picks the variant: `idle` or `working`, and the
//     face carries a marker so the two read differently on a roster.
//
// `randomize` shifts the hash seed for the "roll a new face" affordance; a
// locked face pins the seed the operator chose.

export type BotFaceVariant = "idle" | "working";

function fnv1a(value: string): number {
  let h = 0x811c9dc5;
  for (let i = 0; i < value.length; i += 1) {
    h ^= value.charCodeAt(i);
    h = (h + ((h << 1) + (h << 4) + (h << 7) + (h << 8) + (h << 24))) >>> 0;
  }
  return h >>> 0;
}

/**
 * The deterministic face as an SVG data URL.
 *
 * `seedOffset` is the "roll again" affordance: the same name with a different
 * offset yields a different face, and a locked face stores the offset it liked.
 */
export function botFaceDataUrl(name: string, seedOffset = 0, variant: BotFaceVariant = "idle"): string {
  const base = fnv1a(name.trim().toLowerCase() || "bot");
  const h = (base ^ (seedOffset * 0x9e3779b9)) >>> 0;
  const hue = h % 360;
  const hue2 = (hue + 40 + (h % 60)) % 360;
  const eyeY = 38 + ((h >>> 8) % 10);
  const eyeSpread = 12 + ((h >>> 12) % 8);
  const pupilSize = 4 + ((h >>> 16) % 3);
  const mouthKind = (h >>> 20) % 3; // smile / flat / focused
  const mouthY = eyeY + 16 + ((h >>> 24) % 6);

  const mouth =
    mouthKind === 0
      ? `<path d="M ${50 - eyeSpread} ${mouthY} Q 50 ${mouthY + 8}, ${50 + eyeSpread} ${mouthY}" stroke="rgba(255,255,255,0.9)" stroke-width="3" fill="none" stroke-linecap="round"/>`
      : mouthKind === 1
        ? `<line x1="${50 - eyeSpread + 2}" y1="${mouthY}" x2="${50 + eyeSpread - 2}" y2="${mouthY}" stroke="rgba(255,255,255,0.9)" stroke-width="3" stroke-linecap="round"/>`
        : `<rect x="${50 - eyeSpread + 2}" y="${mouthY - 1}" width="${(eyeSpread - 2) * 2}" height="4" rx="2" fill="rgba(255,255,255,0.85)"/>`;

  const workingBadge =
    variant === "working"
      ? `<g><circle cx="82" cy="82" r="9" fill="#10b981"/><text x="82" y="86" font-size="10" text-anchor="middle" fill="white">⚡</text></g>`
      : "";

  const svg =
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100" width="100" height="100">` +
    `<defs><linearGradient id="bg" x1="0" y1="0" x2="1" y2="1">` +
    `<stop offset="0%" stop-color="hsl(${hue}, 62%, 46%)"/>` +
    `<stop offset="100%" stop-color="hsl(${hue2}, 58%, 34%)"/>` +
    `</linearGradient></defs>` +
    `<rect width="100" height="100" rx="20" fill="url(#bg)"/>` +
    `<circle cx="${50 - eyeSpread}" cy="${eyeY}" r="${pupilSize + 3}" fill="rgba(255,255,255,0.92)"/>` +
    `<circle cx="${50 + eyeSpread}" cy="${eyeY}" r="${pupilSize + 3}" fill="rgba(255,255,255,0.92)"/>` +
    `<circle cx="${50 - eyeSpread}" cy="${eyeY}" r="${pupilSize}" fill="#0f172a"/>` +
    `<circle cx="${50 + eyeSpread}" cy="${eyeY}" r="${pupilSize}" fill="#0f172a"/>` +
    mouth +
    workingBadge +
    `</svg>`;

  return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;
}

/** The face variant a bot's work state implies. */
export function botFaceVariantFor(working: boolean): BotFaceVariant {
  return working ? "working" : "idle";
}
