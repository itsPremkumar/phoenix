const OUTPUT_WINDOW_PERCENT: u32 = 20;

pub(crate) fn bounded_output_tokens(configured_max: u32, context_window: u32) -> u32 {
    if context_window == 0 {
        return configured_max;
    }
    configured_max.min(context_window.saturating_mul(OUTPUT_WINDOW_PERCENT) / 100)
}

pub(crate) const COMPACTION_SUMMARY_MAX_TOKENS: u32 = 3_000;

pub(crate) const COMPACTION_SUMMARY_REASONING_HEADROOM_TOKENS: u32 = 2_500;

const COMPACTION_PROMPT_HEADROOM_TOKENS: usize = 1_000;

pub(crate) fn compaction_summary_output_tokens() -> u32 {
    COMPACTION_SUMMARY_MAX_TOKENS
}

pub(crate) fn compaction_summary_request_allowance() -> u32 {
    COMPACTION_SUMMARY_MAX_TOKENS + COMPACTION_SUMMARY_REASONING_HEADROOM_TOKENS
}

pub(crate) fn compaction_summary_input_reserve() -> usize {
    compaction_summary_request_allowance() as usize + COMPACTION_PROMPT_HEADROOM_TOKENS
}
