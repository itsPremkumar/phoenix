import { serverReason } from "@/lib/server-reasons";

/**
 * The reason a Company OS read failed, as one sentence.
 *
 * `serverReason` strips the "Request failed (HTTP n). " wrapper the API client
 * adds and keeps the Gateway's own words. A failure with no message keeps the
 * standing "no reason" text instead of the generic "Something went wrong.",
 * because on this surface "the server said nothing" is itself the diagnosis.
 */
export function reasonOf(err: unknown): string {
  const reason = serverReason(err);
  return reason.trim() ? reason : "The Gateway gave no reason.";
}
