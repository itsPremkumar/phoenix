#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelUsageRow {
    pub provider: String,
    pub model: String,
    pub requests: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cached_input_tokens: i64,
    /// Sum over priced observations; `cost_unknown` discloses the rest.
    pub cost_micros: i64,
    pub cost_unknown: bool,
    pub total_latency_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DailyUsageRow {
    pub day: String,
    pub requests: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    /// Sum over priced observations; `cost_unknown` discloses the rest.
    pub cost_micros: i64,
    pub cost_unknown: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionUsageRow {
    pub thread_id: String,
    pub title: Option<String>,
    pub text: String,
    pub input_tokens: i64,
    pub output_tokens: i64,
    /// Sum over priced observations; `cost_unknown` discloses the rest.
    pub cost_micros: i64,
    pub cost_unknown: bool,
}
