const CONTEXT_256K: u32 = 256_000;
const CONTEXT_1M: u32 = 1_000_000;

pub const PLAN_TIERS: [&str; 4] = ["moderato", "allegretto", "allegro", "vivace"];

fn is_k27_coding_model(model: &str) -> bool {
    model.to_ascii_lowercase().contains("kimi-for-coding")
}

pub fn context_window_for_plan(plan: &str, model: Option<&str>) -> Option<u32> {
    if let Some(m) = model
        && is_k27_coding_model(m)
    {
        return Some(CONTEXT_256K);
    }
    match plan.trim().to_ascii_lowercase().as_str() {
        "moderato" => Some(CONTEXT_256K),
        "allegretto" | "allegro" | "vivace" => Some(CONTEXT_1M),
        _ => None,
    }
}
