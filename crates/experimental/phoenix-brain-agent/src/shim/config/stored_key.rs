pub const EXISTING_KEY_SENTINEL: &str = "__EXISTING_KEY__";

pub fn real_key(value: &str) -> Option<&str> {
    let typed = value
        .strip_prefix(EXISTING_KEY_SENTINEL)
        .unwrap_or(value)
        .trim();
    (!typed.is_empty()).then_some(typed)
}

pub fn is_real_key(value: &str) -> bool {
    real_key(value).is_some()
}

pub fn is_stored_marker(value: &str) -> bool {
    value.starts_with(EXISTING_KEY_SENTINEL)
}
