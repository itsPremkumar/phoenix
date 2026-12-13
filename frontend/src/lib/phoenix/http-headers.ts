/**
 * HTTP header names shared by the Phoenix client and relay.
 *
 * Keep these in sync with the server constant in
 * `crates/hosts/phoenix-api/src/lib.rs`; a unit test asserts they agree.
 */

/** Correlation header Phoenix sets on every API response. */
export const REQUEST_ID_HEADER = "x-request-id";

/** Fallback some upstream providers use instead of `x-request-id`. */
export const REQUEST_ID_FALLBACK_HEADER = "request-id";
