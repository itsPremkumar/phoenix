/**
 * One owner for the formatting and load-tone rules the vitals surfaces share.
 *
 * `SystemMonitorSection` (the full host screen) and `WorkspaceVitals` (the
 * header strip) read the same snapshot from `fetchSystemVitals`, and each used
 * to carry its own copy of these helpers. The copies had already drifted: the
 * strip rendered `5.3G` while the monitor rendered `5.3 GiB`, and the 70/90
 * thresholds were written out twice. Sharing the rule is the fix; the two
 * screens keep their own density, polling and unique widgets.
 */

/** Tone of a load reading. `gray` means "not measured", never a healthy 0%. */
export type LoadTone = "green" | "amber" | "red" | "gray";

/** Tone from a load percentage. An absent reading is gray, never green. */
export function loadTone(percent: number | null): LoadTone {
  if (percent === null || !Number.isFinite(percent)) return "gray";
  if (percent >= 90) return "red";
  if (percent >= 70) return "amber";
  return "green";
}

/** Background class for a load meter or dot. Gray is the unreported state. */
export function loadToneClass(tone: LoadTone): string {
  if (tone === "red") return "bg-red-500";
  if (tone === "amber") return "bg-amber-500";
  if (tone === "green") return "bg-emerald-500";
  return "bg-muted-foreground/40";
}

/**
 * Human uptime.
 *
 * `totalSeconds <= 0` used to render a bare `—` after the word "up", so
 * `up —` claimed nothing about the duration while looking like a value. The
 * caller labels this with "up", so a zero has to be spelled: a host that has
 * been up for no measurable time is "0m", and only an absent measurement is a
 * dash — which is now worded rather than bare.
 */
export function formatUptime(totalSeconds: number): string {
  if (!Number.isFinite(totalSeconds) || totalSeconds < 0) return "unknown";
  const d = Math.floor(totalSeconds / 86400);
  const h = Math.floor((totalSeconds % 86400) / 3600);
  const m = Math.floor((totalSeconds % 3600) / 60);
  if (d > 0) return `${d}d ${h}h`;
  if (h > 0) return `${h}h ${m}m`;
  return `${m}m`;
}

/**
 * GiB from a megabyte reading.
 *
 * The old guard was `mb <= 0`, which collapsed three different answers into
 * one dash: a host that genuinely has 0 MB free, a host that reported a
 * negative or non-finite value, and a measurement that never arrived. Only the
 * last of those is unknown; the first is a real zero and renders as one.
 */
export function formatGiB(mb: number | null): string {
  if (mb === null || !Number.isFinite(mb) || mb < 0) return "—";
  if (mb === 0) return "0 GiB";
  return `${(mb / 1024).toFixed(1)} GiB`;
}
