// Generated from config/protocol.json — do not edit

/**
 * Wire/storage contract constants generated from `config/protocol.json`.
 *
 * These names are deliberately stable: changing any value would strand data
 * already written under the old key or break an existing invite/SSE consumer.
 * Regenerate this file when the protocol config changes; never hand-edit it.
 */

/** IndexedDB database name for the in-memory chat history mirror. */
export const HISTORY_STORAGE_KEY = "alpha-chat-history";

/** localStorage key holding the operator's own display name. */
export const OPERATOR_NAME_STORAGE_KEY = "alpha_operator_name";

/** localStorage key holding the light/dark/system preference. */
export const THEME_STORAGE_KEY = "alpha_theme_mode";

/** localStorage key holding the comfortable/compact density preference. */
export const DENSITY_STORAGE_KEY = "alpha_density";

/** URI scheme used by connect invites. */
export const INVITE_URI_SCHEME = "alpha://connect";

/** SSE payload keys carrying tool metadata and tool receipts. */
export const SSE_TOOL_META_KEY = "alpha_tool_meta";
export const SSE_TOOL_RECEIPT_KEY = "alpha_tool_receipt";
