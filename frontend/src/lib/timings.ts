/**
 * Shared UI feedback durations, in milliseconds.
 *
 * These are transient-state lifetimes, not animation curves: each value is how
 * long a confirmation, notice or highlight stays visible after the action that
 * produced it. They live here so one behaviour has one value instead of the
 * same millisecond literal copied across components, and so a retune is a
 * single reviewed edit rather than a hunt through call sites.
 */

/** How long a copy/export confirmation stays on its control. */
export const COPIED_FEEDBACK_MS = 2000;

/** How long a downloaded object URL stays alive before it is revoked. */
export const OBJECT_URL_REVOKE_MS = 5000;

/** How long a typing indicator survives without a new typing frame. */
export const TYPING_CLEAR_MS = 3000;

/** How long a transient card notice stays visible. */
export const NOTICE_DISMISS_MS = 4000;

/** How long a search-hit highlight stays visible. */
export const FLASH_HIGHLIGHT_MS = 2600;

/** How long the lion pet's heart stays visible after a pet. */
export const HEART_VISIBLE_MS = 900;

/** How long a short copy flash stays visible. */
export const COPIED_SHORT_MS = 1500;
