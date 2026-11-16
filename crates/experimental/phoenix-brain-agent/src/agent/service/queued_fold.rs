pub(crate) const NOT_DELIVERED_NOTE: &str = "[OpenCrabs] The reply you drafted just now was never delivered to the user: a newer message arrived while you were writing it, and this turn continues with that message. Your draft is in the conversation above, but the user has not seen any of it. Answer both requests in the final reply, restating anything from the draft the user still needs. Do not refer to a previous answer, and do not write a delta like \"as above\".";

pub(crate) fn injected_context(had_draft: bool, queued: &str) -> String {
    if had_draft {
        format!("{NOT_DELIVERED_NOTE}\n\n{queued}")
    } else {
        queued.to_string()
    }
}
