/**
 * Field Web Vitals reporting into the bounded, redacted debug log.
 *
 * INP is the metric that needs attribution before it can be optimized:
 * `inputDelay` (the main thread was busy before the handler ran),
 * `processingDuration` (the handlers themselves) and `presentationDelay`
 * (style, layout and paint after the handlers) each point at a different fix.
 * Lab runs cannot reproduce operator interactions, so the breakdown is
 * recorded from the field.
 *
 * Only numbers, the rating and the interaction target selector are recorded -
 * never prompts, tokens or URLs. The debug log additionally strips URL query
 * strings and secret-shaped text from the selector, as a second line of
 * defence.
 */
import { onCLS, onINP, onLCP } from "web-vitals/attribution";

import { type DebugLog, debugLog } from "./debug-log";

let installed = false;

/**
 * Subscribe the Web Vitals observers exactly once per page.
 *
 * Later calls are no-ops: the `web-vitals` observers are global, so a second
 * install would double every entry in the log. `log` is injectable so tests
 * can read the entries without touching the shared singleton.
 */
export function installPerfReporting(log: DebugLog = debugLog): void {
  if (installed) return;
  installed = true;

  onINP((metric) => {
    log.warn("vitals.inp", {
      value: Math.round(metric.value),
      rating: metric.rating,
      target: metric.attribution.interactionTarget,
      inputDelay: Math.round(metric.attribution.inputDelay),
      processingDuration: Math.round(metric.attribution.processingDuration),
      presentationDelay: Math.round(metric.attribution.presentationDelay),
    });
  });

  onLCP((metric) => {
    log.info("vitals.lcp", { value: metric.value, rating: metric.rating });
  });

  onCLS((metric) => {
    log.info("vitals.cls", { value: metric.value, rating: metric.rating });
  });
}
