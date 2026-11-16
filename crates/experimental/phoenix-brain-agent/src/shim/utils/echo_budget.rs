use crate::shim::utils::string::truncate_chars_tail_preserving;

pub const ECHO_BODY_CAP_CHARS: usize = 3200;

pub const ECHO_BODY_CAP_CHARS_RICH: usize = 30_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OverCap {
    pub total: usize,
    pub rich_dropped: usize,
    pub classic_dropped: usize,
}

impl OverCap {
    pub fn fits_everywhere(&self) -> bool {
        self.rich_dropped == 0 && self.classic_dropped == 0
    }
}

pub fn over_cap(body: &str) -> OverCap {
    OverCap {
        total: body.chars().count(),
        rich_dropped: truncate_chars_tail_preserving(body, ECHO_BODY_CAP_CHARS_RICH).1,
        classic_dropped: truncate_chars_tail_preserving(body, ECHO_BODY_CAP_CHARS).1,
    }
}

pub fn sender_over_cap_signal(body: &str) -> String {
    let cap = over_cap(body);
    if cap.fits_everywhere() {
        return String::new();
    }
    format!(
        " Payload {} chars — rich leg ({} budget) drops {}; classic fallback ({} budget) drops {}.",
        cap.total,
        ECHO_BODY_CAP_CHARS_RICH,
        cap.rich_dropped,
        ECHO_BODY_CAP_CHARS,
        cap.classic_dropped
    )
}
