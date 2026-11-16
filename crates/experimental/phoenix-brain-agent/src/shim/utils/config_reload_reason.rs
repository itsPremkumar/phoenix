const CONTENT_ERRORS: &[&str] = &[
    "duplicate field",
    "unknown field",
    "invalid type",
    "missing field",
    "invalid value",
];

pub(crate) fn is_transient_read_race(reason: &str, file_is_empty_now: bool) -> bool {
    let r = reason.to_lowercase();
    if CONTENT_ERRORS.iter().any(|sig| r.contains(sig)) {
        return false;
    }
    file_is_empty_now || r.contains("unexpected eof") || r.contains("empty")
}
